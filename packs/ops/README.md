# ops pack

Runes for an on-call engineer checking one Linux server. Lookups are
read-only; anything that changes the machine is named and never run.

- `DISKUSAGE` (read, 💽): optional `mount`, `warn_at`; usage per mount.
- `LOADINFO` (read, 🌡️): optional `window` (`one`, `five`, `fifteen`);
  load averages and uptime.
- `SERVICESTATE` (read, ⚙️): required `unit`; active, inactive, failed.
- `UNITLOGS` (read, 🪵): `unit`, `lines`, `level`; recent journal lines.
- `OPENPORTS` (read, 🔌): optional `port`, `limit`; TCP listeners.
- `OPSFINDING` (message, 🧭): `check`, `target`, `state`, plus optional
  `percent`, `port`, `level`, `detail`.
- `OPSACTION` (shell, 🛠️): `action` (`restart_service`, `clear_disk`),
  `target`, `reason`; named only, never run.

## Access
Sample mode reads synthetic `packs/ops/data/` files: `df.txt`,
`uptime.txt`, `services.json`, `journal.json`, `ports.txt`. Live mode
runs only `df -P`, `uptime`, `systemctl is-active NAME`,
`journalctl -u NAME -n N --no-pager [-p LEVEL]` and `ss -ltn`: argument
lists, no shell string, a five-second timeout, a safe unit-name check and
no `sudo`. No `write` or `shell` rune is ever executed.

## Run
Run `PYTHONPATH=packs python3 packs/ops/tool.py --sample <
packs/ops/requests.runes` (or `--live`); `CODE_RUNES=code-runes
sh packs/check-tool.sh ops` checks it. Sample is the default because
`check-tool.sh` passes no mode flag, so the check is the same everywhere.

## Live on this machine
`--live` printed root at 43% used, home at 78%, two workspace mounts at
99%; load 0.20, 0.44, 0.48; sshd active, nginx and fail2ban inactive; no
journal lines for sshd; and 20 local listening TCP sockets (capped). It
noted the absent mount and reported unknown for the log queries.

## Limits
Only TCP listeners, no UDP or owning process; load has no per-core
verdict; live log levels trust `journalctl -p`; a btrfs filesystem can
appear once per subvolume; actions need a person or audited tool.
