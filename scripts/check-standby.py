"""Offline macOS/Linux smoke test: python3 scripts/check-standby.py target/release/gentle-shell-server"""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

MOCK = """
import json, os, sys
from pathlib import Path

pid = os.getpid()
for line in sys.stdin:
    req = json.loads(line)
    kind = req['type']
    data = {}
    if kind == 'get_state':
        data = dict(pid=pid, cwd=os.getcwd(), isStreaming=False, isCompacting=False)
        Path(f'ready-{pid}').touch()
    elif kind == 'get_messages':
        data = dict(messages=[])
    print(json.dumps(dict(type='response', id=req.get('id'), command=kind,
                          success=True, data=data)), flush=True)
"""


def wait_for(check, reason):
    deadline = time.monotonic() + 15
    while not check():
        if time.monotonic() >= deadline:
            raise AssertionError(reason)
        time.sleep(.05)


def exited(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def exercise(peer, stream, work, other):
    def send(kind, **fields):
        peer.sendall((json.dumps(dict(type=kind, **fields)) + '\n').encode())

    def receive(kind):
        for line in stream:
            packet = json.loads(line)
            if packet['type'] == kind:
                return packet
            if packet['type'] in ('error', 'detached'):
                raise AssertionError(packet)
        raise AssertionError(f'Disconnected before {kind}')

    def open_agent(folder):
        send('open', id=folder.name, cwd=str(folder))
        session = receive('opened')['session']
        send('attach', session=session)
        snapshot = receive('snapshot')
        assert snapshot['session'] == session and snapshot['state']['cwd'] == str(folder), snapshot
        return snapshot['state']['pid']

    def ready():
        return {int(p.name.split('-')[1]) for p in work.glob('ready-*')}

    send('hello', version=1)
    assert receive('hello')['prepareAgent'] is True
    settings = work.parent / "gentle/settings.json"
    settings.parent.mkdir(exist_ok=True)
    settings.write_text('{"defaultProvider":"example"}')
    send('prepare', cwd=str(work))
    wait_for(ready, 'No standby reached get_state')
    first, = ready()
    settings.write_text(json.dumps(dict(defaultProvider="example", npmCommand=[
        "/bin/node", "/test/gentle-shell/npm", "--userconfig=x", "--globalconfig=y", "--cache=z", "--update-notifier=false"
    ])))
    for _ in range(4):
        send('prepare', cwd=str(work))
    send('list')
    assert receive('sessions')['sessions'] == []
    assert open_agent(work) == first
    wait_for(lambda: len(ready()) >= 2, 'No replacement after claim')
    spare, = ready() - {first}
    assert open_agent(other) not in (first, spare)
    assert ready() == {first, spare} and not exited(spare)

    # A new workspace setting can change behavior without changing the launch command.
    (work / '.pi').mkdir(exist_ok=True)
    (work / '.pi/settings.json').write_text('{}')
    fresh = open_agent(work)
    assert fresh not in (first, spare)
    wait_for(lambda: exited(spare), 'Stale standby survived the settings change')
    assert ready() == {first, spare, fresh}
    send('prepare', cwd=str(work))
    wait_for(lambda: len(ready()) >= 4, 'No replacement after another hint')
    replacement, = ready() - {first, spare, fresh}
    assert not exited(replacement)
    return replacement


with tempfile.TemporaryDirectory(dir='/tmp') as tmp:
    root = Path(tmp).resolve()
    work, other = root / 'work', root / 'other'
    work.mkdir()
    other.mkdir()
    python = root / 'python'
    python.symlink_to(sys.executable)
    mock = root / 'mock-pi'
    mock.write_text(f'#!{python} -I\n' + MOCK)
    mock.chmod(0o700)
    endpoint = root / 'server'
    env = dict(HOME=str(root), PATH='/usr/bin:/bin:/usr/sbin:/sbin', GENTLE_SHELL_BIN=str(mock),
               GENTLE_SHELL_SERVER_DIR=str(endpoint), GENTLE_SHELL_HOME=str(root / 'gentle'),
               PI_CODING_AGENT_DIR=str(root / 'pi'))
    server = Path(sys.argv[1]).resolve(strict=True)
    subprocess.run([server, 'start'], cwd=root, env=env, check=True, timeout=20)
    try:
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(15)
            peer.connect(str(endpoint / 'server.sock'))
            with peer.makefile('r') as stream:
                standby = exercise(peer, stream, work, other)
    finally:
        subprocess.run([server, 'stop'], cwd=root, env=env, check=True, timeout=20)
    wait_for(lambda: exited(standby), 'Standby survived server shutdown')
    print('Standby visibility, reuse, refill, folder isolation, settings invalidation and shutdown passed.')
