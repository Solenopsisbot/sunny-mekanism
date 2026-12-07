#!/usr/bin/env python3
"""One command on a running game's control socket, without `sunrise-ctl`.

    tools/ctl.py --socket /tmp/run/ctl.sock state
    tools/ctl.py --socket /tmp/run/ctl.sock screenshot /tmp/shot.png

The protocol is one text line in, one JSON line out (`crates/sunrise-sim/src/control.rs`);
`sunrise-ctl` wraps the same lines. Use this when `sunrise-ctl` is not built for the checkout in
hand. Standard library only.
"""
import argparse
import json
import socket
import sys


def command(sock_path: str, line: str, timeout: float) -> str:
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    try:
        sock.connect(sock_path)
        sock.sendall((line + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
        return data.decode(errors="replace").strip()
    finally:
        sock.close()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--socket", required=True, help="the game's --control-socket path")
    parser.add_argument("--timeout", type=float, default=120.0)
    parser.add_argument("--raw", action="store_true", help="print the reply line as it came")
    parser.add_argument("command", nargs=argparse.REMAINDER, help="the command and its arguments")
    args = parser.parse_args()
    line = " ".join(args.command).strip()
    if not line:
        parser.error("a command is required, e.g. state")
    reply = command(args.socket, line, args.timeout)
    if args.raw:
        print(reply)
        return 0
    try:
        parsed = json.loads(reply)
    except json.JSONDecodeError:
        print(reply)
        return 1
    print(json.dumps(parsed, indent=2, sort_keys=True))
    return 0 if parsed.get("ok", True) else 1


if __name__ == "__main__":
    sys.exit(main())
