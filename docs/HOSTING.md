# Servers for several customers on one computer

For whoever runs OmegaQ servers for other companies: a Linux computer (tried with Ubuntu 24.04; planned for 26.04), with one
server for each customer. One server for your own people needs none of this: `omegaq-server setup --data FOLDER`, then
`omegaq-server start --data FOLDER`.

## How it fits together

    people --https--> Caddy (port 443; certificates for all names)
                        | 127.0.0.1:18001, 18002, ...
                      one service for each customer: omegaq@acme, omegaq@globex, ...

Each customer has an account of the computer (`omegaq-acme`), a folder that only this account can read, a limit for the
memory (2 GB), and a version of the program of its own. A server can write only in its own folder. Nothing but Caddy
can be reached from outside. There is no Docker: the server is one program without anything around it.

| Where | What |
|---|---|
| `/opt/omegaq/0.6.0/omegaq-server` | the program, each version in a folder |
| `/srv/omegaq/customers/acme/data` | everything of the customer; `server.conf` there has the options |
| `/srv/omegaq/customers/acme/program` | a link to the version that this customer has |
| `/etc/systemd/system/omegaq@.service` | the service, the same for all; written by the command |
| `/etc/caddy/sites/acme.caddy` | the customer's name; written by the command |
| `/srv/omegaq/removed` | customers that were taken away, until somebody deletes them |

## The computer, once

1. Ubuntu Server with its updates by themselves; SSH with keys only; `ufw` that lets 22, 80 and 443 through.
2. [Caddy](https://caddyserver.com/docs/install#debian-ubuntu-raspbian) from its own packages. In `/etc/caddy/Caddyfile` the address of whoever gets
   its warnings: `{ email you@example.com }`.
3. The names: an entry `*.example.com` in the DNS that points to the computer, so that no customer needs an entry of its own.
4. `OmegaQ-Server-X-linux-x86_64.tar.gz`, unpacked anywhere.

## A new customer

    sudo ./omegaq-server customer add acme --name acme.example.com --backups /mnt/backup/acme

This makes the account, the folder and the settings, starts the service, tells Caddy the name, and shows the password of the
customer's first administrator **once**. People connect to `acme.example.com:443`. If something does not work, nothing of
it stays. Every option of the server can be added, for example `--keep 30`.

The backups belong on another disk, and from there every night to another place (for example with
[restic](https://restic.net)). A backup has what proves to the programs that it is this server: encrypt it there.

## How large a computer

Measured with 69 made-up people who worked at the same time, quickly and without a pause, in projects of 50,000, 10,000 and 3,000 strings
in three languages, with a TM of 300,000 entries for each language (`tools\load.cmd`): the server needed at most 820 MB of
memory, and on average a fifth of two processors. So 2 processors and 4 GB are enough for one customer of that size,
and the limit of 2 GB for each service leaves room. How many customers fit on one computer depends on how many of them
work at the same time; that is not measured.

## Everything else

| | |
|---|---|
| Who is there, and how they are | `sudo omegaq-server customer list` |
| Whether all is well | `sudo omegaq-server customer check` |
| What went wrong | the administrator sees it in the tab *Server*; the whole log is in `data/logs`, a file for each day, for 30 days |
| Why a server does not start | `journalctl -u omegaq@acme` |
| Stop, start | `systemctl stop omegaq@acme`, `systemctl start omegaq@acme` |
| Other options | change `server.conf`, then `systemctl restart omegaq@acme` |
| Take a customer away | `sudo omegaq-server customer remove acme`; the files stay in `/srv/omegaq/removed` |
| Look at a backup | `omegaq-server check-backup FOLDER` |

**A new version:** unpack it and run *its* program: `sudo ./omegaq-server customer update acme`, first for a customer of your own,
then `customer update --all`. The server stops, its data are copied, the new version starts. If it does not answer, the old
version and the old data are put back, and the others are not touched. Meanwhile people work on in their copies.

**A customer back from a backup:**

    systemctl stop omegaq@acme
    mv /srv/omegaq/customers/acme/data /srv/omegaq/customers/acme/data.old
    omegaq-server restore /mnt/backup/acme/"2026-12-28 020000" --data /srv/omegaq/customers/acme/data
    chown -R omegaq-acme:omegaq-acme /srv/omegaq/customers/acme/data
    systemctl start omegaq@acme

A single project comes back without all this: as administrator, *Server > Backups > Projects > Put it back*.

## Being told when something is wrong

Each server says at `https://acme.example.com/api/v1/well` whether all is well: 200 if it is, 503 if somebody should look after it. It says so
to everybody, and nothing else: why, only an administrator sees. It is not well when

- its disk is almost full (`--room`),
- there is no backup of the last two days, or the last one did not work,
- its database cannot be read,
- somebody was forgotten and their name could not be taken out of a file.

Any program that watches web pages can ask it, for example [Uptime Kuma](https://github.com/louislam/uptime-kuma) or a paid service. It has to run **on another
computer**: one that is off says nothing. In addition, a line in root's crontab sends a mail when one of the servers here is not well (the
computer has to be able to send mail):

    MAILTO=you@example.com
    */15 * * * * /opt/omegaq/0.6.0/omegaq-server customer check > /dev/null

The log has numbers instead of the names of people, projects and files, and never a text: it can be passed on.

## Somebody wants to be forgotten

An administrator, or for linguists a project manager, does it: *Server > People > Forget...*. Their name, email and password go at once; within
minutes a name that says nothing takes the place of theirs in every project, TM and term base. **Backups are not changed**: each one goes
after 90 days at the latest, however many are kept (only the newest one always stays). If you copy them elsewhere, delete them there
after that time too. If you make a server of an older backup, look in the book (*Server > Book*) of the one before who was
forgotten since, and do it again there. A single project out of a backup needs nothing: the server does it by itself.

## A customer's own editor

With their name, logo and colours: [CUSTOMERS.md](CUSTOMERS.md).

## New versions of the editor

An administrator puts `OmegaQ-Editor-X.omegaq-update` on the server (*Server > OmegaQ for everybody*). Every editor that
signs in offers it. How such a file is made: [RELEASING.md](RELEASING.md).
