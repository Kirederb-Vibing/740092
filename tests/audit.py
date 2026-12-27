"""Regression checks for session, quota, expiration and data isolation boundaries."""
import json
import os
import subprocess
from pathlib import Path
import sqlite3
import tempfile
import time

from smoke import binary, client, item, launch, password, post, secret


def interrupted_upload(data, sender):
    # Pause an ordinary streamed upload after the file has been opened.
    def stream():
        yield (b'--PK\r\nContent-Disposition: form-data; name="meta"\r\n\r\n'
               + json.dumps(dict(kind='link', ttl=300, files=1)).encode()
               + b'\r\n--PK\r\nContent-Disposition: form-data; name="file"; filename="demo"\r\n\r\n'
               + b'a'*65536)
        for _ in range(150):
            if any(p.stat().st_size for p in (Path(data)/'files').iterdir()):
                break
            time.sleep(.02)
        else:
            raise AssertionError("Upload did not start")
        with client() as other_tab:
            other_tab.cookies.update(sender.cookies)
            post(other_tab, "account", "logout")
        yield b'last\r\n--PK--\r\n'

    result = sender.post('/api/item', content=stream(),
                         headers={'Content-Type':'multipart/form-data; boundary=PK'})
    assert result.status_code == 403, result.status_code
    assert not list((Path(data)/'files').iterdir())


def run(data):
    admin, member, guest = client(), client(), client()
    post(admin, 'auth', 'setup', setup=secret, name='admin', password=password)
    post(admin, 'account', 'user', name='member', password=password, quota=1, cap=1)
    post(member, 'auth', 'login', name='member', password=password)
    interrupted_upload(data, member)
    print("PASS revoked session cannot finish a pending upload")
    post(member, 'auth', 'login', name='member', password=password)
    payload = b'x'*800000
    first = item(member, file=payload, once=True)
    ticket = post(guest,'share','take',key=first['key'])['download']
    assert guest.get('/download/'+ticket).content == payload
    second = item(member, file=payload)
    with sqlite3.connect(Path(data)/'pocketkit.db') as db:
        db.execute('UPDATE items SET expires=unixepoch() WHERE id=?',(second['id'],))
    third = item(member, file=payload)
    post(member, 'share','revoke',id=third['id'])
    print("PASS immediate quota recovery after download and expiry")

    shared = post(member, 'edit', 'list', title='Team')['id']
    post(member, 'edit', 'invite', title='admin', id=shared)
    task = post(member, 'edit', 'task', list=shared, body='Shared reminder')['id']
    assert 'Shared reminder' in admin.get('/tasks').text
    post(admin, 'account','disable',id=2)
    assert 'Shared reminder' not in admin.get('/tasks').text
    for op in ('toggle','deleteTask'):
        post(admin,'edit',op,id=task,status=404)
    post(admin,'edit','task',body='extra',list=shared,status=404)
    post(admin, 'account', 'enable',id=2)
    assert 'Shared reminder' in admin.get('/tasks').text
    print("PASS disabled list owner suspends shared access, reactivation restores it")

    code = item(admin, 'code', body="Not yet approved")
    claim = post(guest,'share','claim',code=code['code'])['key']
    post(admin,'share','reject',id=code['id'],check=claim[:6])
    post(guest,'share','status',key=claim,status=404)
    post(guest,'share','take',key=claim,status=404)
    another = post(guest,'share','claim',code=code['code'])['key']
    assert another != claim
    with sqlite3.connect(Path(data)/'pocketkit.db') as db:
        db.execute('UPDATE items SET expires=unixepoch() WHERE id=?',(code['id'],))
    post(admin,'share','approve',id=code['id'],check=another[:6],status=404)
    post(guest,'share','take',key=another,status=404)
    print("PASS re-claim after rejection and expired approval denial")

    n = post(admin, 'edit','note',body='Original draft')
    post(admin,'edit','note',**n,body='Saved on another device')
    post(admin,'edit','deleteNote',**n,status=409)
    assert 'Saved on another device' in admin.get('/notes').text
    post(admin,'edit','snippet',body='Private snippet text')
    with sqlite3.connect(Path(data)/'pocketkit.db') as db:
        assert db.execute("SELECT COUNT(*) FROM activity WHERE label IN ('Original draft','Private snippet text')").fetchone()[0]==0
    print("PASS stale note deletion blocked, private text excluded from activity logs")


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as data:
        bad = subprocess.run([binary], env={**os.environ,'DATA_DIR': data, 'SETUP_TOKEN': 'too-short',
                            'BIND':'127.0.0.1:0'},capture_output=True,timeout=10)
        assert bad.returncode != 0 and b'SETUP_TOKEN' in bad.stderr and b'too-short' not in bad.stderr
        print("PASS invalid first-run configuration fails without logging the token")
        proc = launch(data)
        try:
            run(data)
        finally:
            proc.terminate()
            proc.wait()
