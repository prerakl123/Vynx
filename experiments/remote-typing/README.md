# M0: typing on a slow remote host

Checks that typing stays instant when the project lives on a server, over the system's own `ssh`.

- The client edits its own copy of the text and sends numbered edits.
- The agent on the host applies them, and sends back positions and suggested changes based on older text. The client moves these past anything typed since. If they touch what the person is typing, the person wins.
- The agent keeps running when the connection drops. After 1.5 s of silence the client keeps the old connection, races new ones against it, and resends whatever the agent missed.
- Large transfers wait behind small messages, and only 256 KB may be on its way at once.

`run.sh` needs Linux, root, `sshd` and `/dev/net/tun`. It builds two isolated networks joined by a link that delays real packets, and removes them afterwards.

    cargo build --release
    #      name  one-way-ms jitter bytes/s keys bulk-bytes window outage-ms
    ./run.sh slow   100       0    1000000 800  0          0      0
    ./run.sh bulk   100       0    1000000 800  10000000   262144 0
    ./run.sh outage 100       0    1000000 700  0          0      7700

"Typing" is measured from when a key is due to when the changed text is ready to draw. Drawing is measured in the toolkit experiment. Random packet loss and several open files are not tested.

This is throwaway code.
