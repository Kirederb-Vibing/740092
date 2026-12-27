"""Integration test against a real PocketKit process. Requires httpx."""
import concurrent.futures
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time
import httpx

binary = os.environ.get('BINARY', 'target/debug/pocketkit')
url = 'http://127.0.0.1:39124'
secret = secrets.token_hex(24)
password = secrets.token_hex(12)
def client():
    return httpx.Client(base_url=url, headers={'X-PocketKit':'1'}, trust_env=False, timeout=15)

def launch(data):
    proc = subprocess.Popen([binary], env={**os.environ,'DATA_DIR':data, 'BIND':url[7:],
        'SETUP_TOKEN':secret, 'SECURE_COOKIE':'false','UPLOAD_MB':'1','QUOTA_MB':'2'})
    with client() as c:
        for i in range(100):
            if proc.poll() is not None:
                raise RuntimeError('Startup failed')
            try:
                if c.get('/health').text=='ok':
                    return proc
            except httpx.ConnectError:
                time.sleep(.05)
    proc.terminate()
    raise RuntimeError('No health response')

def post(c,path,op='',status=200,**body):
    r=c.post('/api/'+path,json={'op':op,**body})
    assert r.status_code==status,(path,op,r.status_code,r.text[:60])
    if status==200:
        return r.json()

def item(c,kind='link',file=None,status=200,**kw):
    parts=[('meta',(None,json.dumps({'kind':kind,'ttl':86400,**kw})))]
    if file is not None:
        parts.append(('file',('../../fil.txt',file,'text/plain')))
    r=c.post('/api/item',files=parts)
    assert r.status_code==status,(r.status_code,r.text[:80])
    if status==200:
        return r.json()

def run(data):
    global proc
    a,b,g=client(),client(),client()
    assert 'Opret administrator' in a.get('/').text
    assert httpx.post(url+'/api/auth',trust_env=False).status_code==403
    post(a,'auth','setup',name='owner',password=password,setup='wrong',status=403)
    post(a,'auth','setup',name='owner',password=password,setup=secret)
    post(g,'auth','setup',name='other',password=password,setup=secret,status=403)
    post(a,'account','user',name='member',password=password,quota=2,cap=1)
    post(b,'auth','login',name='member',password='wrong',status=403)
    post(b,'auth','login',name='member',password=password)
    post(b,'account','disable',id=1,status=403)
    assert b.get('/admin').status_code==403
    assert g.get('/notes').status_code==303
    for route in ['','notes','tasks','shares','admin','clipboard','shortcuts','tools','search?q=foo']:
        assert a.get('/'+route).status_code==200,route
    n=post(a,'edit','note',title='Private',body='secret\n<script>')
    post(a,'edit','pin',id=n['id'])
    assert a.post('/api/edit',json=dict(op='deleteNote',id=n['id']),headers={'Sec-Fetch-Site':'cross-site'}).status_code==403
    post(a,'edit','note',title='Årsplan',body='Øvelser')
    assert 'Årsplan' in a.get('/search',params={'q':'øvelser'}).text
    post(a,'edit','shortcut',title='For alle',url='https://example.org',icon='file',**{'global':True})
    assert 'For alle' in b.get('/shortcuts').text
    post(b,'edit','shortcut',title='Bad',url='javascript:void(0)',icon='file',status=400)
    post(b,'edit','shortcut',title='No',url='https://example.org',icon='file',status=403,**{'global':True})
    post(a,'edit','snippet',body='Private snippet')
    assert 'Private snippet' not in b.get('/tools').text
    assert 'secret' in a.get('/').text and '<script>' not in a.get('/').text
    assert 'secret' not in b.get('/notes').text
    post(b,'edit','deleteNote',id=n['id'],status=404)
    item(b,note=n['id'],status=404)
    snap=item(a,note=n['id'])
    post(a,'edit','note',body='Second',**n)
    post(a,'edit','note',body='Lost edit',status=409,**n)
    assert 'secret' in post(g,'share','take',key=snap['key'])['body']
    lid=post(a,'edit','list',title='Team')['id']
    post(b,'edit','task',list=lid,body='No',status=404)
    post(a,'edit','invite',id=lid,title='member')
    post(a,'edit','lines',id=n['id'],list=lid)
    assert 'Second' in b.get('/tasks').text
    task=post(b,'edit','task',body='Do this',list=lid,deadline='2029-01-02')
    post(a,'edit','toggle',id=task['id'])
    post(a,'edit','remove',id=lid,title='member')
    post(b,'edit','toggle',id=task['id'],status=404)
    print('PASS authentication, CSRF, isolation, notes, snapshots, lists')
    clip=item(a,'clip',file=b'private file')
    path='/clip/'+str(clip['id'])
    assert b.get(path).status_code==404
    assert a.get(path).content==b'private file'
    assert '..' not in a.get(path).headers['content-disposition']
    item(a,file=b'x'*1048577,status=413)
    big=item(a,file=b'x'*1048576)
    item(a,file=b'x'*1048576,status=507)
    post(a,'share','revoke',id=big['id'])
    limited=item(a,'user',recipient='member',body='message')
    post(g,'share','take',key=limited['key'],status=404)
    assert post(b,'share','take',key=limited['key'])['body']=='message'
    link=item(a,password='pw',once=True,clip=clip['id'])
    post(g,'share','take',key=link['key'],status=403)
    def ticket(key,**kw):
        return '/download/'+post(g,'share','take',key=key,**kw)['download']
    tickets=[ticket(link['key'],password='pw') for _ in range(2)]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        results=list(pool.map(g.get,tickets))
    assert sorted(r.status_code for r in results)==[200,404]
    assert any(r.content==b'private file' for r in results)
    revoke=item(a,file=b'data')
    download=ticket(revoke['key'])
    post(b,'share','revoke',id=revoke['id'],status=404)
    post(a,'share','revoke',id=revoke['id'])
    assert g.get(download).status_code==404
    req=item(a,'request',password='pw',once=True)
    item(g,key=req['key'],file=b'evil',status=403)
    upload=item(g,key=req['key'],file=b'guest',password='pw')
    item(g,key=req['key'],file=b'again',password='pw',status=404)
    assert a.get('/clip/'+str(upload['id'])).content==b'guest'
    assert 'private file' not in g.get('/s/'+req['key']).text
    code=item(a,'code',body='approved')
    assert len(code['code'])==6 and 295<=code['expires']-time.time()<=301
    claim=post(g,'share','claim',code=code['code'])['key']
    post(g,'share','take',key=claim,status=404)
    post(b,'share','approve',id=code['id'],check=claim[:6],status=404)
    post(a,'share','approve',id=code['id'],check=claim[:6])
    assert post(g,'share','take',key=claim)['body']=='approved'
    for i in range(4):
        post(g,'share','claim',code=code['code'],status=404)
    post(g,'share','claim',code=code['code'],status=429)
    print('PASS upload limits, quotas, recipients, single use race, revocation, guest upload, approval and rate limiting')
    expired=item(a,file=b'expired')
    with sqlite3.connect(Path(data)/'pocketkit.db') as db:
        filename=db.execute('SELECT path FROM items WHERE id=?',(expired['id'],)).fetchone()[0]
        db.execute('UPDATE items SET expires=unixepoch()-1 WHERE id=?',(expired['id'],))
    post(g,'share','take',key=expired['key'],status=404)
    proc.terminate();proc.wait()
    proc=launch(data)
    assert not (Path(data)/'files'/filename).exists()
    assert a.get(path).content==b'private file'
    assert 'Second' in a.get('/notes').text
    post(a,'account','reset',id=2,password=password)
    assert b.get('/tasks').status_code==303
    post(b,'auth','login',name='member',password=password)
    post(a,'account','disable',id=2)
    assert b.get('/tasks').status_code==303
    post(b,'auth','login',name='member',password=password,status=403)
    post(g,'auth','login',name='owner',password=password)
    post(a,'account','all')
    assert g.get('/notes').status_code==303
    for _ in range(7):
        post(g,'auth','login',name='owner',password='x'*513,status=400)
    post(g,'auth','login',name='owner',password=password,status=429)
    print('PASS expiry, cleanup, restart persistence, password reset, disabled user, session revocation and login throttle')

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as data:
        proc=launch(data)
        try:
            run(data)
        finally:
            proc.terminate()
            proc.wait()
