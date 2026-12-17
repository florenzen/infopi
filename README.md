# infokiosk

## Setting up the Raspberry Pi

The kiosk runs on a Raspberry Pi 3 B with the Raspberry Pi Touch Display 2. Once the Pi is reachable over SSH, Ansible from the DevContainer sets up the rest, including the display rotation and the touch input.

### Write the SD card

In the Raspberry Pi Imager:

1. **Device:** Raspberry Pi 3.
2. **Operating system:** under "Raspberry Pi OS (other)", choose "Raspberry Pi OS Lite (64-bit)". Don't use a desktop variant: its desktop would compete with the kiosk for the display.
3. **Customisation:**
   - **Hostname:** `infokiosk`.
   - **User name:** `pi`, which the inventory expects. The password is your choice.
   - **Wi-Fi:** network name, password and country.
   - **Time zone and keyboard layout.**
   - **SSH:** enabled, with public-key authentication only. Paste your public key.

Don't set any display or kernel options here; Ansible takes care of them.

### Prepare the Pi

1. **Network:** connect the Pi over Wi-Fi only. The firewall allows SSH only on `wlan0` (`infokiosk_admin_interface`), so an Ethernet connection gets cut off during the first playbook run.
2. **sudo without a password:** log in once with `ssh pi@infokiosk.local` and allow it for `pi`. Sudo ignores files in `/etc/sudoers.d` whose names contain a dot.

   ```sh
   echo 'pi ALL=(ALL) NOPASSWD: ALL' | sudo tee /etc/sudoers.d/010_ansible
   sudo chmod 0440 /etc/sudoers.d/010_ansible
   sudo visudo -c
   ```

   `sudo -n true` must then succeed without asking for a password.

### Run Ansible

1. **Address:** if the DevContainer can't resolve `infokiosk.local`, set `ansible_host` of `infokiosk` in `ansible/inventory.yml` to the Pi's IP address instead, make it fixed in the router, and add it to `infokiosk_tls_ips` in `ansible/group_vars/pi.yml`. The playbook checks the server over HTTPS by that address.
2. **Host key:** in a DevContainer terminal, log in once and answer `yes` to the host key question. Ansible can't ask, and without the key it fails with "Host key verification failed". A login from the host machine doesn't count: the DevContainer has its own `known_hosts`.

   ```sh
   ssh pi@infokiosk.local true
   ```

   If it warns "REMOTE HOST IDENTIFICATION HAS CHANGED" after reinstalling the Pi, remove the old key with `ssh-keygen -R infokiosk.local` and log in again.

3. **First run:** in the DevContainer, run `just site infokiosk`.
   - It builds the release binaries and creates the CA on first use. The CA lives in `~/.infokiosk-ca` on the host, and its key never goes to the Pi.
   - It installs everything and reboots the Pi once, for `config.txt` and the kernel command line.
   - It prints the password of the first admin user, `admin`. Change it after the first login.
4. **Check the display:**
   - **Picture:** it must be landscape. If it is upside down, switch `infokiosk_rotation` between `90` and `270` in `ansible/group_vars/pi.yml` and run `just site infokiosk` again. That setting rotates both the picture and the touch input.
   - **Touch:** tapping a tab must hit that tab, and swiping must follow your finger.

### Later

- **New version:** `just deploy infokiosk` installs new binaries. It rolls back if they don't come up.
- **Locked out of the admin app:** `just reset-password infokiosk` sets a new random password for `admin`.
- **Trusting the certificate:** the admin app is at `https://infokiosk.local/`. Install its CA certificate on your devices; `/ca.crt` serves it.
