# Optional CPU power reader

The dashboard itself runs unprivileged. On a machine with readable Intel or AMD RAPL package domains the optional system service measures changes in package energy once a second. It publishes only a monotonic timestamp, aggregate watts and a reserved field. The dashboard ignores samples older than three seconds. No raw energy files are made public.

From the repository root, inspect the service and Rust helper in `src/bin/activity-power.rs` before installing them.

```sh
tools/build
sudo integrations/systemd/manage install "$USER"
systemctl status activity-power.service
```

Log out and back in for the new group membership. Verify `activity-charts doctor --json` reports `data.devices.package_reader` as true. The files are installed in `/usr/local/lib/activity-charts` and `/etc/systemd/system`. The manager checks the recorded file identities, contents and effective unit before updates or removal. It leaves legacy installations and overridden services untouched. Existing readers can continue supplying the same sample format.

```sh
sudo integrations/systemd/manage remove
```

Removal leaves the activity-power group and membership intact. The helper does not alter power limits or kernel permissions. Unsupported hardware can run the dashboard without this service.
