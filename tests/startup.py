"""Run an unpacked release with an isolated user profile. Localhost only."""
import base64, json, os, queue, re, socket, subprocess, sys, tempfile, threading
import urllib.error, urllib.request
from pathlib import Path

binary = Path(sys.argv[1]).resolve(strict=True)
local = urllib.request.build_opener(urllib.request.ProxyHandler({}))

def check_startup(data):
    env = {k:v for k,v in os.environ.items()
           if k.upper() in {'SYSTEMROOT','WINDIR','TMP','TEMP','USERPROFILE','HOME','LANG'}}
    if os.name == 'nt':
        env['PATH'] = str(Path(env['SYSTEMROOT'])/'System32')
    else:
        env['RELAY_MASTER_KEY'] = base64.b64encode(os.urandom(32)).decode()
    env['RELAY_DATA_DIR'] = str(data)
    other = socket.socket()
    try:
        other.bind(('127.0.0.1',8787))
        other.listen()
    except OSError:
        other.close()
    token = ''
    for iteration in range(2):
        proc = subprocess.Popen([str(binary),'serve'], env=env, cwd=data, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            q = queue.Queue()
            def read_stdout(stdout=proc.stdout, lines=q):
                for line in stdout:
                    lines.put(line)
            threading.Thread(target=read_stdout, daemon=True).start()
            for _ in range(4):
                result = re.search(rb'(http://127\.0\.0\.1:\d+)/#([A-Za-z0-9_-]{43})',q.get(timeout=12))
                if result:
                    break
            assert result
            url = result[1].decode()
            assert not url.endswith(':8787')
            old_token, token = token, result[2].decode()
            assert token != old_token
            def request(path, body=None, auth=token):
                r = urllib.request.Request(url+path, headers={'Authorization':'Bearer '+auth,
                                           'Content-Type':'application/json'},
                                           data=json.dumps(body).encode() if body is not None else None)
                with local.open(r,timeout=5) as reply:
                    return json.load(reply)
            status = request('/api/status')
            assert status['persistent'] and not status['test_mode']
            if (binary.parent/'src/agent.rs').exists():
                assert status['project']
                assert 'src/agent.rs' in request('/api/project')['paths']
            if not iteration:
                assert not status['auto']
                assert request('/api/settings', {'auto':True})['auto']
            else:
                assert status['auto']
                try:
                    request('/api/status',auth=old_token)
                    raise AssertionError('session not revoked on restart')
                except urllib.error.HTTPError as ex:
                    assert ex.code == 401
        finally:
            proc.terminate()
            proc.wait(timeout=6)
    other.close()
    assert (data/'desktop.sqlite3').exists()
    env['RELAY_MASTER_KEY'] = base64.b64encode(os.urandom(32)).decode()
    result = subprocess.run([str(binary),'serve'],env=env,cwd=data,timeout=10,
                            stdin=subprocess.DEVNULL,capture_output=True)
    assert result.returncode != 0 and b'http://127.' not in result.stdout
    print('PASS clean profile, occupied port, persisted preferences, session renewal, wrong key refused')

with tempfile.TemporaryDirectory(prefix='relay-test-') as tmp:
    check_startup(Path(tmp))
