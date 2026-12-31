# Wireless setup

This guide explains how to prepare a Linux computer and a phone for Android Auto over Wi-Fi. The phone first learns over Bluetooth which Wi-Fi network to join, then connects to the service application over that network. The guide is for developers and testers.

Wi-Fi Protected Access 2 (WPA2) protects the network. The network has a name (service set identifier, SSID). Its access point has a hardware address (basic service set identifier, BSSID).

> [!IMPORTANT]
> Wi-Fi and Bluetooth **must** be configured before a run. The SDK creates no access point, opens no firewall port and pairs no phone. Do all steps of this guide first.

## Table of Contents

- [Prerequisites](#prerequisites)
- [Assumptions](#assumptions)
- [Security](#security)
- [Create the access point](#create-the-access-point)
- [Allow the phone through the firewall](#allow-the-phone-through-the-firewall)
- [Pair the phone](#pair-the-phone)
- [Run the application](#run-the-application)
- [Undo the setup](#undo-the-setup)
- [Errors](#errors)
- [Troubleshooting](#troubleshooting)
- [Related documents](#related-documents)

## Prerequisites

- An Android phone with wireless Android Auto, Bluetooth and Wi-Fi.
- A Wi-Fi adapter that can be an access point, on 5 GHz for the command in [Create the access point](#create-the-access-point), and a Bluetooth adapter.
- A second network connection if the computer must stay online: the access point adapter cannot join another network at the same time.
- The [Docker image](docker.md#build-the-image) or a [native build](native-build.md).
- The packages of [Software to run over Wi-Fi](native-build.md#software-to-run-over-wi-fi):
  - NetworkManager (`nmcli`);
  - BlueZ (the Linux Bluetooth service, `bluetoothctl`);
  - PipeWire, for the Bluetooth hands-free service.
- Administrator rights (`sudo`) for the firewall rule.
- The tools and certificate of [Running the service application with Docker](docker.md#prerequisites).

## Assumptions

- The computer runs Linux with NetworkManager, BlueZ and PipeWire. The commands are written for NetworkManager 1.46 and BlueZ 5.72.
- The commands use the address `10.42.0.1` for the access point. [Create the access point](#create-the-access-point) shows how to read yours.
- Not verified: your distribution, adapters and phone. See [issue #125](https://github.com/honghai25985/android-auto-sdk/issues/125).

## Security

The application does not check the certificate of the phone, so anyone on the Wi-Fi network who reaches the port can start a session. The network **must** use WPA2 with a password that only you know. The password reaches a phone only over an authenticated (paired) Bluetooth link.

## Create the access point

1. Find the name of the adapter for the access point. Use a name of type `wifi` from the first column as `<adapter>`:

   ```bash
   nmcli device status
   ```

2. Make a random password and keep it in a file that only you can read:

   ```bash
   (umask 077; tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20 > ~/.config/aa-wifi-password)
   ```

3. Create the access point on the 5 GHz band. Replace `<adapter>`.
   - For a phone or adapter without 5 GHz, use `band bg channel 6`. The sound can then break up.
   - While `nmcli` runs, other users of the computer can see the password in the process list.

   ```bash
   nmcli device wifi hotspot \
       ifname <adapter> \
       con-name aa-head-unit \
       ssid aa-head-unit \
       band a \
       channel 36 \
       password "$(cat ~/.config/aa-wifi-password)"
   ```

4. Read the hardware address of the access point. The application needs it as `--wifi-bssid`:

   ```bash
   cat /sys/class/net/<adapter>/address
   ```

5. Read the address of the computer on this network. The application listens on it, as the first part of `--wifi-listen`:

   ```bash
   nmcli -g IP4.ADDRESS device show <adapter>
   ```

   It prints an address such as `10.42.0.1/24`. Leave out `/24`.

6. Check that the port is free:

   - `5288` is the port in this guide, but any free port works.
   - Only a header line means that nothing listens on it.

   ```bash
   ss -ltn 'sport = :5288'
   ```

After a restart of the computer, start the access point again:

```bash
nmcli connection up aa-head-unit
```

## Allow the phone through the firewall

With the `ufw` firewall, allow incoming connections on the access point adapter. This opens every port of the computer to the devices of this network.

```bash
sudo ufw allow in on <adapter>
```

## Pair the phone

1. Start `bluetoothctl`. The next commands are typed at its prompt.

   ```bash
   bluetoothctl
   ```

2. With more than one Bluetooth adapter, list them:

   ```text
   list
   ```

3. Then choose one by the address in the list:

   ```text
   select <adapter address>
   ```

4. Let the phone find the computer:

   ```text
   discoverable on
   ```

5. On the phone, pair with the computer in the Bluetooth settings, and accept the code on both.
6. List the paired devices. The address in front of the phone's name is `<phone address>`:

   ```text
   devices Paired
   ```

7. Stop being visible:

   ```text
   discoverable off
   ```

8. Leave `bluetoothctl`:

   ```text
   quit
   ```

## Run the application

Run the application from the Docker image or from a native build. [Arguments of the service application](arguments.md) explains every argument. Take the values from these places:

| Value | Where it comes from |
|---|---|
| `<certificate file>`, `<key file>` | Your own files, see [Running the service application with Docker](docker.md#prerequisites) |
| `10.42.0.1:5288` | The address and port of [Create the access point](#create-the-access-point), steps 5 and 6 |
| `aa-head-unit` | The network name given in step 3 there |
| `<access point address>` | Step 4 there |
| `<phone address>` | [Pair the phone](#pair-the-phone), step 6 |

### With Docker

This command shows a window on an X11 desktop. Replace `<directory>` with the full path of the directory that holds `cert.pem` and `key.pem`.

> [!TIP]
> To take the phone over USB as well, see [Run over Wi-Fi](docker.md#run-over-wi-fi).

> [!WARNING]
> `apparmor=unconfined` removes the AppArmor protection of this container. The container can then talk to every service that your user can reach on the system D-Bus.

1. Copy the password file to `<directory>`:

   ```bash
   install -m 600 ~/.config/aa-wifi-password <directory>/aa-wifi-password
   ```

2. Start the container:

   ```bash
   docker run \
       --rm -it \
       --user "$(id -u):$(id -g)" \
       --network host \
       -v <directory>:/data \
       -v "$XDG_RUNTIME_DIR/pulse/native":/run/pulse \
       -e PULSE_SERVER=unix:/run/pulse \
       -v /run/dbus/system_bus_socket:/run/dbus/system_bus_socket \
       --security-opt apparmor=unconfined \
       --device /dev/dri \
       --group-add "$(stat -c %g /dev/dri/renderD128)" \
       --group-add "$(getent group video | cut -d: -f3)" \
       -e DISPLAY="$DISPLAY" \
       -v /tmp/.X11-unix:/tmp/.X11-unix \
       -v "$XAUTHORITY":/tmp/xauthority \
       -e XAUTHORITY=/tmp/xauthority \
       aa-service run \
           --cert /data/cert.pem \
           --key /data/key.pem \
           --wifi-listen 10.42.0.1:5288 \
           --wifi-ssid aa-head-unit \
           --wifi-password-file /data/aa-wifi-password \
           --wifi-bssid <access point address> \
           --bt-phone <phone address>
   ```

Not verified: a wireless session in a container with a phone. See [issue #121](https://github.com/honghai25985/android-auto-sdk/issues/121).

### From a native build

Build and run with the `gstreamer` and `wireless` features:

```bash
cargo run -p aa-service \
    --features wireless \
    -- run \
        --cert <certificate file> \
        --key <key file> \
        --wifi-listen 10.42.0.1:5288 \
        --wifi-ssid aa-head-unit \
        --wifi-password-file ~/.config/aa-wifi-password \
        --wifi-bssid <access point address> \
        --bt-phone <phone address>
```

### After the application starts

Keep Bluetooth and Wi-Fi of the phone on. If Android Auto does not start, pair the phone again while the application runs.

The application calls the `--bt-phone` phone while no Bluetooth link and no session exist. The call comes **15 s** after the last call returned or the last exchange ended.

The application prints these lines before a session starts:

| Line | Meaning |
|---|---|
| `a phone opened the Bluetooth link` | The exchange started |
| `network sent to the phone` | The phone asked for the network and got it |
| `cannot connect: the phone has not connected` | Still waiting for the phone over Wi-Fi |
| `cannot call the phone` | The `--bt-phone` call failed |
| `wireless start-up: ...` | The exchange failed; the reason follows |

If you end Android Auto on the phone, the application calls and answers no phone until one of these happens:

- that phone's Bluetooth disconnects and connects again;
- you restart the application;
- with `--usb-device`, you plug the phone in over USB and unplug it.

## Undo the setup

1. Remove the access point, the firewall rule and the password file:

   ```bash
   nmcli connection delete aa-head-unit
   sudo ufw delete allow in on <adapter>
   rm ~/.config/aa-wifi-password
   ```

   With Docker, also remove the copy:

   ```bash
   rm <directory>/aa-wifi-password
   ```

2. Remove the pairing on the computer, and also on the phone:

   ```bash
   bluetoothctl remove <phone address>
   ```

## Errors

The application ends with exit status `1` for these.

| Message | Action |
|---|---|
| `cannot listen on ...; is the access point up?` | Start the access point, and check the address |
| `the password file must hold 8 to 63 bytes of text` | Make the file again |
| `this build has no wireless; ...` | Build with `--features wireless` |
| A message about Bluetooth, or about the profile being in use | Turn Bluetooth on. Stop any other head unit program: only one can offer the profile |

## Troubleshooting

- **The phone says that the Wi-Fi network has no internet.**
  - Android Auto can still run over this network. The phone can use its mobile data for the internet.
- **The phone says it is connecting, but nothing happens.**
  - Check that the application is running. See [issue #125](https://github.com/honghai25985/android-auto-sdk/issues/125).
- **The application prints nothing about a phone.**
  - Remove the pairing on both sides and pair again while the application runs.
- **`network sent to the phone`, then only `cannot connect`.**
  - The phone did not reach the port. Check the firewall rule, and that the phone can use the band of the access point.
- **The sound breaks up.**
  - Use 5 GHz if the phone has it.
  - The sound can break up on 2.4 GHz. Bluetooth on the same adapter can also make the Wi-Fi delay long.
  - See [issue #89](https://github.com/honghai25985/android-auto-sdk/issues/89).

## Related documents

- [Running the service application with Docker](docker.md)
- [Arguments of the service application](arguments.md)
- [Design](design.md#wireless-start-up)
- [Verification](verification.md)
