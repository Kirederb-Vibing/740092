"""Smoke-test an already built PocketKit image on an isolated Compose project."""
import tempfile
import os,secrets,time,httpx,subprocess,tarfile,io,json
from pathlib import Path
suffix=secrets.token_hex(4)
secret=secrets.token_hex(32)
pw=secrets.token_hex(16)
os.environ['SETUP_TOKEN']=secret
os.environ['LISTEN_IP']='127.0.0.1'
os.environ['SECURE_COOKIE']='true'
os.environ['QUOTA_MB']='30'
os.environ['UPLOAD_MB']='10'
project='pktest'+suffix
url='http://127.0.0.1:39125'
# Only change the host port and image tag for this disposable project.
tempdir=tempfile.TemporaryDirectory()
compose=Path(tempdir.name)/'deploy.yaml'
compose.write_text(Path('compose.yaml').read_text().replace('build: .','').replace(':8080:8080',':39125:8080'))
def dc(*args,body=None):
    return subprocess.check_output(['docker','compose','-f',str(compose),'-p',project,*args],input=body)
c=httpx.Client(base_url=url,headers={'X-PocketKit':'1'},trust_env=False)
def health():
    for _ in range(60):
        try:
            if c.get('/health').text=='ok':return
        except httpx.HTTPError:pass
        time.sleep(.2)
    raise RuntimeError('No response')
def up():
    dc('up','-d','--no-build')
    health()
    assert dc('exec','-T','pocketkit','id','-u').strip()==b'10001'
def down():
    dc('down','-v')
try:
    up()
    r=c.post('/api/auth',json=dict(op='setup',name='anna',password=pw,setup=secret))
    r.raise_for_status()
    cookie=r.headers['set-cookie']
    assert all(v in cookie for v in ['__Host-pocketkit','HttpOnly','Secure','SameSite=Lax'])
    c.headers['cookie']=cookie.split(';')[0]
    assert 'Oversigt' in c.get('/').text
    assert 'quickShort' in c.get('/static/da.js').text
    payload=os.urandom(8388608)
    result=c.post('/api/item',files=[('meta',(None,json.dumps(dict(kind='clip',ttl=86400)))),('file',('test.bin',payload))])
    result.raise_for_status()
    path='/clip/'+str(result.json()['id'])
    assert c.get(path).content==payload
    print('PASS non-root read-only Compose, TLS cookie attributes and 8 MiB upload/download')
    dc('restart','pocketkit')
    health()
    assert c.get(path).content==payload
    dc('stop','pocketkit')
    args=['run','--rm','--no-deps','-T','--entrypoint','tar','pocketkit','-C','/data']
    backup=dc(*args,'-czf','-','.')
    with tarfile.open(fileobj=io.BytesIO(backup)) as tar:
        assert './pocketkit.db' in tar.getnames()
    down()
    project+='restore'
    dc(*args,'-xzf','-',body=backup)
    up()
    assert c.get(path).content==payload
    print('PASS volume restart and backup restored to a fresh volume')
finally:
    down()
