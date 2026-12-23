# openandroiddex-tun

The engine behind the Internet tab's "Every program through the phone"
(`doc/phone-internet.md`, "Every program").

The tab's own way points the computer's proxy setting at a relay, and a
program that does not follow that setting goes out by the computer's own
network. With the switch on, the phone's own USB tethering is the adapter
(Windows makes it, with no administrator and nothing installed), and the
phone hands that traffic to the app (`openandroiddex-wmd`, `NetTap`) instead
of sending it around the phone's VPN. This crate takes those packets, over
adb, and turns each flow back into a connection to the same relay: then every
program goes out the way the phone does, the phone's VPN included.

| File | What it is |
|---|---|
| `src/link.rs` | The packets to and from the phone, over a connection, each with its length in front |
| `src/engine.rs` | The packets made into connections to the relay (smoltcp), run in the app's own process |
| `src/dns.rs` | The engine's own answers to name questions |
| `src/owner.rs` | Which program a connection belongs to (Windows' table of connections) |
| `src/adapter.rs` | The little the engine needs of any adapter, and the adapter of the tests on Linux |

The desktop app is the only user of the crate (`tether/every.rs` there), and
only on Windows.

## Tests

```sh
cargo test --lib
```

The engine against a real kernel, in a Linux container (the test is root
there, and the adapter is the container's own, so nothing of the computer
the app is built on is touched):

```sh
docker build -t oadx-tun-test test
docker run --rm --cap-add NET_ADMIN --device /dev/net/tun -v "$PWD":/src:ro \
  -v oadx-tun-target:/target -v oadx-tun-registry:/root/.cargo/registry \
  oadx-tun-test bash /src/test/engine-on-linux.sh
```

`test/stand-ins.py` plays the relay and a website inside the container, and
`examples/engine-on-linux.rs` is the engine on a Linux adapter.
