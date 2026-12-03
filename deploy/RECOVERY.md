# Finance startup recovery

The December 3 outage left Finance containers absent while the existing database
volume remained intact. The installed root deployer was older than the repository
and could not back up a stopped database. The cause of container removal was not
established; this recovery does not claim to prevent every outage.

Install reviewed scripts as root, keeping timestamped backups of existing files:

```sh
install -m 0755 deploy/finance-start.sh /usr/local/sbin/finance-start
install -m 0755 deploy/finance-deploy.sh /usr/local/sbin/finance-deploy
install -m 0755 deploy/finance-deploy-ssh.sh /usr/local/sbin/finance-deploy-ssh
install -m 0644 deploy/finance.service /etc/systemd/system/finance.service
systemctl daemon-reload
systemctl enable --now finance.service
```

The service starts the installed release after boot or Docker restart, sharing
the deployment lock. It refuses startup if the existing database is missing,
does not pull images, recreate running containers, restore backups, or stop
containers when the service is stopped. Failed starts retry every 30 seconds.
It is not a periodic watchdog for later container removal or application hangs.

CI checks the installed deployer's SHA256 before deployment. An administrator
must install reviewed script updates manually; CI cannot replace root code.
Keep shell files LF-normalized so installed and repository hashes match.

Validate with `python3 -m unittest discover -s tests -p test_finance_recovery.py`,
`bash -n`, `shellcheck`, `systemd-analyze verify`, service status and public health.
Do not delete production containers or reboot the host merely to test recovery.
