//! The Android Auto profile in `BlueZ`.
//!
//! Responsibilities: registering the profile, handing over phone connections,
//! connecting to a known phone and telling whether it is connected.
//!
//! Does not own: the messages on the link, pairing or the adapter's settings.
//!
//! Dependencies: `zbus`, whose own thread answers the calls of `BlueZ`.
//!
//! Constraints: every call blocks. The profile requires authentication, so
//! only a paired phone reaches the link.
//!
//! Protocol source: LIVI at `5fe982f4`
//! (`native/crates/livi-helper-stack/src/bt.rs`) for the UUID, channel and
//! service record, which one phone connected to. The hands-free gateway
//! profile to connect to a phone is from `livi-helper-stack/src/reconnect.rs`
//! and unverified. Unlike that source, authentication is required. Based on
//! LIVI by Lasse Heitgres (<https://github.com/f-io/LIVI>).

use std::collections::HashMap;
use std::fmt;
use std::os::fd::OwnedFd;
use std::str::FromStr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use aa_platform::Transport;
use zbus::blocking::fdo::{DBusProxy, ObjectManagerProxy};
use zbus::blocking::{Connection, Proxy, connection};
use zbus::fdo::ManagedObjects;
use zbus::zvariant::{self, ObjectPath, OwnedValue, Value};

use crate::link::transport;

/// UUID of the service that a phone looks for to start wireless Android Auto.
const UUID: &str = "4de17a00-52cb-11e6-bdf4-0800200c9a66";
/// RFCOMM channel of the service.
const CHANNEL: u16 = 8;
/// The phone's hands-free audio gateway profile.
const HANDS_FREE_GATEWAY: &str = "0000111f-0000-1000-8000-00805f9b34fb";
/// Service record: the UUID as the only class, L2CAP and RFCOMM channel 8, the
/// public browse group and a name. Naming the serial port class as well is
/// reported to make Android reject the record.
const SERVICE_RECORD: &str = r#"<record>
 <attribute id="0x0001"><sequence><uuid value="4de17a00-52cb-11e6-bdf4-0800200c9a66"/></sequence></attribute>
 <attribute id="0x0004"><sequence><sequence><uuid value="0x0100"/></sequence>
  <sequence><uuid value="0x0003"/><uint8 value="0x08"/></sequence></sequence></attribute>
 <attribute id="0x0005"><sequence><uuid value="0x1002"/></sequence></attribute>
 <attribute id="0x0100"><text value="Android Auto Wireless"/></attribute>
</record>"#;

/// Bus name of the Bluetooth service.
const BLUEZ: &str = "org.bluez";
/// Object path of the profile this process offers.
const PROFILE_PATH: &str = "/io/aa_receiver/profile";
/// Interface of a remote device object.
const DEVICE: &str = "org.bluez.Device1";
/// Interface of a Bluetooth adapter object.
const ADAPTER: &str = "org.bluez.Adapter1";
/// Bytes of a Bluetooth address.
const ADDRESS_BYTES: usize = 6;
/// Phone connections that wait for [`Profile::accept`]; one that arrives when
/// the queue is full is closed, and the phone tries again. Choice of this
/// project: one in use and one behind it.
const WAITING_CONNECTIONS: usize = 2;
/// How long `BlueZ` has to answer a call. Connecting a phone that is out of
/// range takes about 20 s; choice of this project, above that.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// A Bluetooth device address, written `AA:BB:CC:DD:EE:FF`.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address([u8; ADDRESS_BYTES]);

/// The text is not a Bluetooth address.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseAddressError;

impl fmt::Display for ParseAddressError {
    /// Writes what was expected.
    ///
    /// Satisfies: F-13, DS-12
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a Bluetooth address such as AA:BB:CC:DD:EE:FF")
    }
}

impl std::error::Error for ParseAddressError {}

impl FromStr for Address {
    type Err = ParseAddressError;

    /// Reads six pairs of hexadecimal digits separated by colons.
    ///
    /// # Errors
    ///
    /// [`ParseAddressError`] for anything else.
    ///
    /// Satisfies: F-13, DS-12
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut bytes = [0; ADDRESS_BYTES];
        let mut parts = text.split(':');
        for byte in &mut bytes {
            let part = parts.next().ok_or(ParseAddressError)?;
            // `from_str_radix` alone would also take a sign or one digit.
            if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(ParseAddressError);
            }
            *byte = u8::from_str_radix(part, 16).map_err(|_| ParseAddressError)?;
        }
        match parts.next() {
            None => Ok(Self(bytes)),
            Some(_) => Err(ParseAddressError),
        }
    }
}

impl fmt::Display for Address {
    /// Writes the address as `BlueZ` does.
    ///
    /// Satisfies: F-13, DS-12
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.map(|byte| format!("{byte:02X}")).join(":"))
    }
}

/// Why Bluetooth cannot be used.
///
/// Satisfies: F-13, DS-12
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BluetoothError {
    /// The system bus or the Bluetooth service cannot be reached.
    Unavailable(String),
    /// Another program already offers the Android Auto profile.
    ProfileInUse,
    /// The Bluetooth service refused a request.
    Refused(String),
}

impl fmt::Display for BluetoothError {
    /// Writes the reason in words.
    ///
    /// Satisfies: F-13, DS-12
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(why) => write!(f, "Bluetooth is not available: {why}"),
            Self::ProfileInUse => {
                f.write_str("another program already offers the Android Auto Bluetooth profile")
            }
            Self::Refused(why) => write!(f, "Bluetooth refused: {why}"),
        }
    }
}

impl std::error::Error for BluetoothError {}

/// Returns the error of a request that `BlueZ` answered with `name`.
///
/// Satisfies: F-13, DS-12
fn register_error(name: &str, detail: &str) -> BluetoothError {
    let text = format!("{name}: {detail}");
    if name == "org.bluez.Error.NotPermitted" && detail.contains("already registered") {
        BluetoothError::ProfileInUse
    } else if name.starts_with("org.bluez.Error.") {
        BluetoothError::Refused(text)
    } else {
        BluetoothError::Unavailable(text)
    }
}

/// Returns the error of a failed D-Bus call.
///
/// Satisfies: F-13, DS-12
fn bus_error(error: &zbus::Error) -> BluetoothError {
    match error {
        zbus::Error::MethodError(name, detail, _) => {
            register_error(name, detail.as_deref().unwrap_or_default())
        }
        other => BluetoothError::Unavailable(other.to_string()),
    }
}

/// Returns the address in the object path of a device, as in
/// `/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF`.
///
/// Satisfies: F-13, DS-12
fn address_of(path: &str) -> Option<Address> {
    let (_, name) = path.rsplit_once("/dev_")?;
    name.replace('_', ":").parse().ok()
}

/// What `BlueZ` calls on this process.
struct Handler {
    /// Where connections go, until `BlueZ` drops the profile.
    connections: Option<SyncSender<(Address, OwnedFd)>>,
}

/// Returns the handler of a profile and the receiver of its connections.
///
/// Satisfies: F-13, DS-12
fn handler() -> (Handler, Receiver<(Address, OwnedFd)>) {
    let (sender, receiver) = mpsc::sync_channel(WAITING_CONNECTIONS);
    let handler = Handler {
        connections: Some(sender),
    };
    (handler, receiver)
}

impl Handler {
    /// Queues the socket `fd` of the device at `path`. It is closed if the
    /// path names no address or the queue is full.
    ///
    /// Satisfies: F-13, DS-12
    fn offer(&mut self, path: &str, fd: zvariant::OwnedFd) {
        if let (Some(connections), Some(address)) = (&self.connections, address_of(path)) {
            // What cannot be queued is dropped, which closes the socket.
            let _ = connections.try_send((address, fd.into()));
        }
    }

    /// Ends the queue, so that the receiver learns that no more will come.
    ///
    /// Satisfies: F-13, DS-12
    fn drop_profile(&mut self) {
        self.connections = None;
    }
}

// The D-Bus interface fixes the signatures (arguments by value, methods that
// do not use `self`).
#[allow(clippy::needless_pass_by_value, clippy::unused_self)]
#[zbus::interface(name = "org.bluez.Profile1")]
impl Handler {
    /// A phone connected: `device` is its object path, `fd` its socket;
    /// `properties` is not used.
    ///
    /// Satisfies: F-13, DS-12
    fn new_connection(
        &mut self,
        device: ObjectPath<'_>,
        fd: zvariant::OwnedFd,
        properties: HashMap<String, OwnedValue>,
    ) {
        drop(properties);
        self.offer(device.as_str(), fd);
    }

    /// `BlueZ` asks to drop the phone at `device`. Nothing is closed here: the
    /// link ends when its reader sees the socket fail (unverified that it does
    /// when only this profile is disconnected).
    ///
    /// Satisfies: F-13, DS-12
    fn request_disconnection(&self, device: ObjectPath<'_>) {
        drop(device);
    }

    /// `BlueZ` dropped the profile.
    ///
    /// Satisfies: F-13, DS-12
    fn release(&mut self) {
        self.drop_profile();
    }
}

/// Returns the last connection that waits, closing the older ones, or waits up
/// to `timeout` for one.
///
/// # Errors
///
/// [`RecvTimeoutError::Disconnected`] once the profile was dropped.
///
/// Satisfies: F-13, DS-12
fn newest(
    connections: &Receiver<(Address, OwnedFd)>,
    timeout: Duration,
) -> Result<(Address, OwnedFd), RecvTimeoutError> {
    let first = connections.recv_timeout(timeout)?;
    Ok(connections.try_iter().last().unwrap_or(first))
}

/// One adapter's knowledge of a phone.
#[derive(Debug, PartialEq, Eq)]
struct Candidate<P> {
    /// Object path of the device.
    path: P,
    /// Whether the two are paired.
    paired: bool,
    /// Whether they are connected.
    connected: bool,
}

/// Returns the paired candidate, a connected one first, or `None`. An unpaired
/// device is never chosen, so that connecting cannot start a pairing.
///
/// Satisfies: F-13, DS-12
fn choose<P>(candidates: impl IntoIterator<Item = Candidate<P>>) -> Option<Candidate<P>> {
    candidates
        .into_iter()
        .filter(|candidate| candidate.paired)
        .max_by_key(|candidate| candidate.connected)
}

/// The registered Android Auto profile. Dropping it unregisters it, as
/// `BlueZ` does for a process that leaves the bus. It can move to another
/// thread but not be shared between threads.
///
/// Satisfies: F-13, DS-12
pub struct Profile {
    /// Connection to the system bus, which keeps the registration.
    bus: Connection,
    /// Phone connections that `BlueZ` handed over.
    connections: Receiver<(Address, OwnedFd)>,
    /// Bus name of the `BlueZ` process that holds the registration.
    owner: String,
}

/// Returns an error unless one of the adapters, told by whether each is
/// powered, can be used.
///
/// # Errors
///
/// [`BluetoothError::Unavailable`] if there is no powered adapter.
///
/// Satisfies: F-13, DS-12
fn require_power(powered: impl IntoIterator<Item = bool>) -> Result<(), BluetoothError> {
    if powered.into_iter().any(|on| on) {
        Ok(())
    } else {
        Err(BluetoothError::Unavailable(
            "no Bluetooth adapter is powered on".into(),
        ))
    }
}

/// Returns every object of `BlueZ` with its interfaces and properties.
///
/// # Errors
///
/// Why the Bluetooth service cannot be asked.
///
/// Satisfies: F-13, DS-12
fn managed_objects(bus: &Connection) -> Result<ManagedObjects, BluetoothError> {
    ObjectManagerProxy::builder(bus)
        .destination(BLUEZ)
        .and_then(|builder| builder.path("/"))
        .and_then(zbus::blocking::proxy::Builder::build)
        .map_err(|e| bus_error(&e))?
        .get_managed_objects()
        .map_err(|e| BluetoothError::Unavailable(e.to_string()))
}

/// Returns whether the property `value` is there and true.
///
/// Satisfies: F-13, DS-12
fn flag(value: Option<&OwnedValue>) -> bool {
    value.is_some_and(|v| matches!(**v, Value::Bool(true)))
}

/// Offers the Android Auto profile on every Bluetooth adapter. Pairing and
/// discoverability are set up outside.
///
/// # Errors
///
/// [`BluetoothError::ProfileInUse`] if another program offers it, or why the
/// Bluetooth service cannot be used, also when no adapter is powered on. An
/// adapter switched off later is not noticed.
///
/// Satisfies: F-13, DS-12
pub fn register() -> Result<Profile, BluetoothError> {
    let (handler, connections) = handler();
    let bus = connection::Builder::system()
        .and_then(|builder| builder.method_timeout(CALL_TIMEOUT).build())
        .map_err(|e| bus_error(&e))?;
    bus.object_server()
        .at(PROFILE_PATH, handler)
        .map_err(|e| bus_error(&e))?;
    let options: HashMap<&str, Value<'_>> = HashMap::from([
        ("Role", Value::from("server")),
        ("Channel", Value::from(CHANNEL)),
        ("ServiceRecord", Value::from(SERVICE_RECORD)),
        ("RequireAuthentication", Value::from(true)),
        ("RequireAuthorization", Value::from(false)),
    ]);
    let adapters = managed_objects(&bus)?;
    require_power(
        adapters
            .values()
            .filter_map(|interfaces| interfaces.get(ADAPTER))
            .map(|adapter| flag(adapter.get("Powered"))),
    )?;
    let path = ObjectPath::from_static_str_unchecked(PROFILE_PATH);
    Proxy::new(&bus, BLUEZ, "/org/bluez", "org.bluez.ProfileManager1")
        .and_then(|manager| manager.call_method("RegisterProfile", &(path, UUID, options)))
        .map_err(|e| bus_error(&e))?;
    let owner = owner_of_bluez(&bus)?;
    Ok(Profile {
        bus,
        connections,
        owner,
    })
}

/// Returns the bus name of the process that is `BlueZ` now.
///
/// # Errors
///
/// [`BluetoothError::Unavailable`] if the bus cannot name the owner of
/// `org.bluez`.
///
/// Satisfies: F-13, DS-12
fn owner_of_bluez(bus: &Connection) -> Result<String, BluetoothError> {
    let unavailable = |why: String| BluetoothError::Unavailable(why);
    let daemon = DBusProxy::new(bus).map_err(|e| bus_error(&e))?;
    let name = BLUEZ
        .try_into()
        .map_err(|e: zbus::names::Error| unavailable(e.to_string()))?;
    daemon
        .get_name_owner(name)
        .map(|owner| owner.to_string())
        .map_err(|e| unavailable(e.to_string()))
}

impl Profile {
    /// Returns the next phone that connects, with its link, or `None` if none
    /// did within `timeout`. Of several that wait, the newest wins.
    ///
    /// # Errors
    ///
    /// [`BluetoothError::Unavailable`] once the registration is lost, as after
    /// a restart of the Bluetooth service: register again. Also if a
    /// connection cannot be used.
    ///
    /// Satisfies: F-13, DS-12
    pub fn accept(
        &self,
        timeout: Duration,
    ) -> Result<Option<(Address, Transport)>, BluetoothError> {
        match newest(&self.connections, timeout) {
            Ok((address, fd)) => transport(fd)
                .map(|link| Some((address, link)))
                .map_err(|e| BluetoothError::Unavailable(e.to_string())),
            // A service that died says nothing, so look who answers now.
            Err(RecvTimeoutError::Timeout) if owner_of_bluez(&self.bus)? == self.owner => Ok(None),
            Err(RecvTimeoutError::Timeout) => Err(BluetoothError::Unavailable(
                "the Bluetooth service restarted".into(),
            )),
            Err(RecvTimeoutError::Disconnected) => Err(BluetoothError::Unavailable(
                "the profile is no longer served".into(),
            )),
        }
    }

    /// Asks `BlueZ` to connect the paired `phone`, which is meant to make a
    /// phone open the Android Auto link (unverified). Blocks until `BlueZ`
    /// answers.
    ///
    /// # Errors
    ///
    /// [`BluetoothError::Refused`] if `phone` is not paired or `BlueZ` cannot
    /// connect it, as when it is out of range.
    ///
    /// Satisfies: F-13, DS-12
    pub fn connect_phone(&self, phone: Address) -> Result<(), BluetoothError> {
        let (path, _) = self
            .device(phone)?
            .ok_or_else(|| // Without the address: callers print this.
            BluetoothError::Refused("the phone is not a paired device".into()))?;
        Proxy::new(&self.bus, BLUEZ, path, DEVICE)
            .and_then(|device| device.call_method("ConnectProfile", &(HANDS_FREE_GATEWAY,)))
            .map_err(|e| bus_error(&e))?;
        Ok(())
    }

    /// Asks `BlueZ` to drop every Bluetooth connection with the paired
    /// `phone`, audio included. Blocks until `BlueZ` answers.
    ///
    /// # Errors
    ///
    /// [`BluetoothError::Refused`] if `phone` is not paired or `BlueZ` refuses,
    /// [`BluetoothError::Unavailable`] if the Bluetooth service cannot be
    /// asked.
    ///
    /// Satisfies: F-13, DS-12
    pub fn disconnect_phone(&self, phone: Address) -> Result<(), BluetoothError> {
        let (path, _) = self
            .device(phone)?
            .ok_or_else(|| // Without the address: callers print this.
            BluetoothError::Refused("the phone is not a paired device".into()))?;
        Proxy::new(&self.bus, BLUEZ, path, DEVICE)
            .and_then(|device| device.call_method("Disconnect", &()))
            .map_err(|e| bus_error(&e))?;
        Ok(())
    }

    /// Returns whether the paired `phone` has a Bluetooth connection to this
    /// computer; `false` also if it is not paired.
    ///
    /// # Errors
    ///
    /// Why the Bluetooth service cannot be asked.
    ///
    /// Satisfies: F-13, DS-12
    pub fn is_connected(&self, phone: Address) -> Result<bool, BluetoothError> {
        Ok(self.device(phone)?.is_some_and(|(_, connected)| connected))
    }

    /// Returns the object path of the paired `phone` and whether it is
    /// connected. A phone that several adapters know counts for the one it is
    /// connected to.
    ///
    /// # Errors
    ///
    /// Why the Bluetooth service cannot be asked.
    ///
    /// Satisfies: F-13, DS-12
    fn device(
        &self,
        phone: Address,
    ) -> Result<Option<(ObjectPath<'static>, bool)>, BluetoothError> {
        let objects = managed_objects(&self.bus)?;
        let candidates = objects
            .into_iter()
            .filter(|(path, _)| address_of(path.as_str()) == Some(phone))
            .filter_map(|(path, interfaces)| {
                let device = interfaces.get(DEVICE)?;
                Some(Candidate {
                    paired: flag(device.get("Paired")),
                    connected: flag(device.get("Connected")),
                    path: path.into_inner(),
                })
            });
        Ok(choose(candidates).map(|found| (found.path, found.connected)))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    use super::*;

    /// `BlueZ` names a device object after the phone's address.
    ///
    /// Test case: TC-323
    /// Verifies: F-13
    #[test]
    fn the_address_comes_from_the_device_path() {
        let address = address_of("/org/bluez/hci1/dev_F0_8A_76_58_0A_D5");
        assert_eq!(address, "F0:8A:76:58:0A:D5".parse().ok());
        for bad in ["/org/bluez/hci1", "/org/bluez/hci1/dev_F0", ""] {
            assert_eq!(address_of(bad), None, "{bad:?}");
        }
    }

    /// A second program that offers the profile gets a clear error.
    ///
    /// Test case: TC-324
    /// Verifies: F-13
    #[test]
    fn an_already_registered_uuid_is_profile_in_use() {
        let error = register_error("org.bluez.Error.NotPermitted", "UUID already registered");
        assert_eq!(error, BluetoothError::ProfileInUse);
        let error = register_error("org.bluez.Error.InvalidArguments", "bad record");
        assert_eq!(
            error,
            BluetoothError::Refused("org.bluez.Error.InvalidArguments: bad record".into())
        );
        let error = register_error("org.freedesktop.DBus.Error.ServiceUnknown", "no bluez");
        assert!(matches!(error, BluetoothError::Unavailable(_)));
    }

    /// Only a paired device is ever connected to; a connected one is preferred
    /// among several adapters.
    ///
    /// Test case: TC-325
    /// Verifies: F-13
    #[test]
    fn only_a_paired_device_is_chosen() {
        let device = |path, paired, connected| Candidate {
            path,
            paired,
            connected,
        };
        assert_eq!(choose([device("seen", false, true)]), None);
        let all = [
            device("seen", false, true),
            device("idle", true, false),
            device("up", true, true),
        ];
        assert_eq!(choose(all), Some(device("up", true, true)));
    }

    /// Returns a socket pair: the end `BlueZ` would hand over, and the phone's.
    fn socket() -> (zvariant::OwnedFd, UnixStream) {
        let (near, far) = UnixStream::pair().expect("socket pair");
        far.set_nonblocking(true).expect("mode");
        (OwnedFd::from(near).into(), far)
    }

    /// Returns whether the other end of `phone` was closed.
    fn closed(mut phone: &UnixStream) -> bool {
        matches!(phone.read(&mut [0; 1]), Ok(0))
    }

    /// Connections that nobody takes do not pile up, and the newest one kept
    /// wins.
    ///
    /// Test case: TC-326
    /// Verifies: F-13
    #[test]
    fn waiting_connections_are_bounded_and_the_newest_wins() {
        let (mut handler, connections) = handler();
        let path = |last| format!("/org/bluez/hci0/dev_00_00_00_00_00_0{last}");
        let phones: Vec<UnixStream> = (1..=3)
            .map(|last| {
                let (fd, phone) = socket();
                handler.offer(&path(last), fd);
                phone
            })
            .collect();
        assert!(closed(&phones[2]), "a full queue closes the new socket");
        let (address, _fd) = newest(&connections, Duration::ZERO).expect("one waits");
        assert_eq!(Some(address), address_of(&path(2)));
        assert!(closed(&phones[0]), "the replaced socket is closed");
    }

    /// The caller learns that `BlueZ` dropped the profile.
    ///
    /// Test case: TC-327
    /// Verifies: F-13
    #[test]
    fn a_released_profile_is_reported() {
        let (mut handler, connections) = handler();
        handler.drop_profile();
        let result = newest(&connections, Duration::ZERO);
        assert_eq!(result.map(|_| ()), Err(RecvTimeoutError::Disconnected));
    }

    /// `BlueZ` takes the registration with no usable adapter, so it is checked.
    ///
    /// Test case: TC-343
    /// Verifies: F-13
    #[test]
    fn no_powered_adapter_is_unavailable() {
        for none in [&[][..], &[false, false]] {
            let result = require_power(none.iter().copied());
            assert!(matches!(result, Err(BluetoothError::Unavailable(_))));
        }
        assert_eq!(require_power([false, true]), Ok(()));
    }
}
