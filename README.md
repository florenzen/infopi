# InfoPi

## Setting up the Raspberry Pi

InfoPi runs on a Raspberry Pi 3 B with the Raspberry Pi Touch Display 2. Once the Pi is reachable over SSH, Ansible from the DevContainer sets up the rest, including the display rotation and the touch input.

### Write the SD card

In the Raspberry Pi Imager:

1. **Device:** Raspberry Pi 3.
2. **Operating system:** under "Raspberry Pi OS (other)", choose "Raspberry Pi OS Lite (64-bit)". Don't use a desktop variant: its desktop would compete with InfoPi for the display.
3. **Customisation:**
   - **Hostname:** `infopi`.
   - **User name:** `pi`, which the inventory expects. The password is your choice.
   - **Wi-Fi:** network name, password and country.
   - **Time zone and keyboard layout.**
   - **SSH:** enabled, with public-key authentication only. Paste your public key.

Don't set any display or kernel options here; Ansible takes care of them.

### Prepare the Pi

1. **Network:** connect the Pi over Wi-Fi only. The firewall allows SSH only on `wlan0` (`infopi_admin_interface`), so an Ethernet connection gets cut off during the first playbook run.
2. **sudo without a password:** log in once with `ssh pi@infopi.local` and allow it for `pi`. Sudo ignores files in `/etc/sudoers.d` whose names contain a dot.

   ```sh
   echo 'pi ALL=(ALL) NOPASSWD: ALL' | sudo tee /etc/sudoers.d/010_ansible
   sudo chmod 0440 /etc/sudoers.d/010_ansible
   sudo visudo -c
   ```

   `sudo -n true` must then succeed without asking for a password.

### Run Ansible

1. **Address:** if the DevContainer can't resolve `infopi.local`, set `ansible_host` of `infopi` in `ansible/inventory.yml` to the Pi's IP address instead, make it fixed in the router, and add it to `infopi_tls_ips` in `ansible/group_vars/pi.yml`. The playbook checks the server over HTTPS by that address.
2. **Host key:** in a DevContainer terminal, log in once and answer `yes` to the host key question. Ansible can't ask, and without the key it fails with "Host key verification failed". A login from the host machine doesn't count: the DevContainer has its own `known_hosts`.

   ```sh
   ssh pi@infopi.local true
   ```

   If it warns "REMOTE HOST IDENTIFICATION HAS CHANGED" after reinstalling the Pi, remove the old key with `ssh-keygen -R infopi.local` and log in again.

3. **First run:** in the DevContainer, run `just site infopi`.
   - It builds the release binaries and creates the CA on first use. The CA lives in `~/.infopi-ca` on the host, and its key never goes to the Pi.
   - It installs everything and reboots the Pi once, for `config.txt` and the kernel command line.
   - It prints the password of the first admin user, `admin`. Change it after the first login.
4. **Check the display:**
   - **Picture:** it must be landscape. If it is upside down, switch `infopi_rotation` between `90` and `270` in `ansible/group_vars/pi.yml` and run `just site infopi` again. That setting rotates both the picture and the touch input.
   - **Touch:** tapping a tab must hit that tab, and swiping must follow your finger.

### Later

- **New version:** `just deploy infopi` installs new binaries. It rolls back if they don't come up.
- **Locked out of the admin app:** `just reset-password infopi` sets a new random password for `admin`.
- **Trusting the certificate:** the admin app is at `https://infopi.local/`. Install its CA certificate on your devices; `/ca.crt` serves it.

## Testing without the Pi: a virtual machine

The inventory's `infopi-vm` runs the full setup, including the display client, in a virtual machine on the host. The VM has the host's architecture (arm64 on Apple Silicon, x64 on a PC), and `just` builds for it natively. It runs Debian 13, which Raspberry Pi OS is based on; Raspberry Pi OS itself doesn't run usefully in a VM.

### Create the VM

Use the Debian 13 netinst image for the host's architecture, with 2 CPUs, 2 GB of memory and a 16 GB disk.

- **macOS:** in UTM, choose "Virtualize" and "Linux".
  - **Display:** `virtio-gpu-pci`, not a GL variant. The VM has no 3D, so the display client renders in software.
  - **Network:** "Shared Network". The VM gets an address like `192.168.64.x`.
  - **App Nap:** macOS slows the VM almost to a standstill while UTM is in the background. Keep UTM in front, or switch App Nap off for it with `defaults write com.utmapp.UTM NSAppSleepDisabled -bool YES`.
- **Linux:** in virt-manager (libvirt with KVM), create a VM from the image.
  - **Display:** video model "Virtio", with 3D acceleration off.
  - **Network:** the default NAT network. The VM gets an address like `192.168.122.x`.

### Install Debian

1. **Hostname:** `infopi-vm`.
2. **Root password:** leave it empty. The installer then gives the first user sudo.
3. **User name:** `pi`, which the inventory expects.
4. **Software:** only "SSH server" and "standard system utilities", no desktop environment. Like on the Pi, a desktop would compete with InfoPi for the screen.

### Prepare the VM

1. **Address and interface:** log in on the VM's console and run `ip -4 addr`. Note the address and the network interface, like `enp0s1` in UTM or `enp1s0` in virt-manager. Keep the address fixed with a DHCP reservation in UTM or libvirt; otherwise it can change.
2. **Inventory:** set `ansible_host` of `infopi-vm` in `ansible/inventory.yml` to the address, and `infopi_admin_interface` in `ansible/group_vars/vm.yml` to the interface. The firewall allows SSH only on that interface, and the playbook stops if the VM doesn't have it.
3. **SSH key:** on the host, copy your key with `ssh-copy-id pi@<address>`.
4. **sudo without a password:** as on the Pi, see [Prepare the Pi](#prepare-the-pi).
5. **Host key:** in a DevContainer terminal, log in once with `ssh pi@<address> true` and answer `yes`.
6. **Snapshot:** shut the VM down and save its state before the first Ansible run. To test `just site` on a fresh system again, go back to it instead of reinstalling.
   - **virt-manager:** take a snapshot under "Manage Snapshots".
   - **UTM:** clone the VM, which copies its disk. Keep the clone as the fresh state and work in the original, so its address stays the same.

### Set up InfoPi in the VM

Run `just site infopi-vm` in the DevContainer. It builds for the host's architecture and sets up the VM like the Pi, without the Pi-specific parts: display overlay, touch controller, Wi-Fi and backlight.

- **Display:** the display client shows in the VM's window. The mouse stands in for touch, and blanking only draws black.
- **Admin app:** at `https://<address>/`, with the same CA as the Pi.
- **Later:** `just deploy infopi-vm` and `just reset-password infopi-vm` work as on the Pi.
