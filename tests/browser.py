"""Headless Chromium checks. Requires playwright and httpx."""
import os
import tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
from smoke import launch,url,secret,password,client,post

def test(browser,images):
    context=browser.new_context(viewport={'width':1360,'height':930})
    p=context.new_page()
    p.set_default_timeout(12000)
    errors=[]
    p.on('pageerror',lambda e: errors.append(str(e)))
    def goto(path=''):
        p.goto(url+'/'+path)
        assert not errors,errors
    def screenshot(name):
        p.wait_for_timeout(200)
        p.screenshot(path=str(images/(name+'.png')))
    def click(action):
        p.locator('[data-do="'+action+'"]').first.click()
    def submit(form='dialog form'):
        with p.expect_navigation():
            p.locator(form+' .primary').click()
    goto()
    screenshot('setup')
    p.fill('[name=setup]',secret)
    p.fill('[name=name]','anna')
    p.fill('[name=password]',password)
    submit('.auth')
    p.wait_for_selector('.quick')
    screenshot('empty')
    c=client()
    post(c,'auth','login',name='anna',password=password)
    for title,body in [('Rejseplan','Tog fra København kl. 08.15'),('Projektidéer','Del skitserne med holdet'),('Indkøb til fredag','Kaffe, brød og lidt frugt')]:
        note=post(c,'edit','note',title=title,body=body)
        post(c,'edit','pin',id=note['id'])
    for title in ['Bestil togbilletter','Send rapporten','Køb kaffe']:
        post(c,'edit','task',body=title,priority=2 if 'rapport' in title else 0)
    for title,ic in [('OmniTools','tool'),('Immich','photo'),('Paperless','file')]:
        post(c,'edit','shortcut',title=title,url='https://example.org/',icon=ic)
    goto()
    screenshot('home')
    click('send')
    p.fill('dialog textarea','Shared securely')
    p.click('dialog .primary')
    p.wait_for_selector('.qr img')
    key=p.input_value('dialog [name=url]')
    assert key.startswith(url+'/s/')
    guest=browser.new_page()
    guest.goto(key)
    guest.click('button.primary')
    assert guest.inner_text('pre')=='Shared securely'
    guest.goto(url+'/receive')
    goto('shares')
    click('send')
    p.fill('dialog textarea','Transfer with approval')
    p.select_option('dialog [name=kind]',value='code')
    p.click('dialog button[type=submit]')
    code=p.inner_text('.number')
    guest.fill('[name=code]',code)
    guest.click('button.primary')
    control=guest.inner_text('.number')
    p.wait_for_selector('#approval strong')
    assert control in p.inner_text('#approval strong')
    click('approve')
    guest.click('button.primary',timeout=12000)
    assert guest.inner_text('pre')=='Transfer with approval'
    goto('shares')
    click('receive')
    click('request')
    p.click('dialog button[type=submit]')
    guest.goto(p.input_value('dialog [name=url]'))
    guest.set_input_files('input[type=file]',{'name':'upload.txt','mimeType':'text/plain','buffer':b'Incoming from guest'})
    guest.click('button.primary')
    guest.wait_for_selector('#public:has-text("Filen er sendt")')
    goto('clipboard')
    assert 'upload.txt' in p.inner_text('.clip')
    with p.expect_navigation():
        click('toNote')
    goto('notes')
    assert 'Incoming from guest' in p.inner_text('main')
    goto('shares')
    click('send')
    p.set_input_files('dialog input[type=file]',{'name':'file.txt','mimeType':'text/plain','buffer':b'Download me'})
    p.click('dialog button[type=submit]')
    guest.goto(p.input_value('dialog [name=url]'))
    with guest.expect_download() as downloaded:
        guest.click('button.primary')
    assert downloaded.value.path().read_bytes()==b'Download me'
    guest.close()
    goto('notes')
    click('note')
    p.fill('dialog textarea','Autosaved on my computer')
    p.wait_for_selector('dialog small:text("Gemt")')
    p.keyboard.press('Escape')
    p.wait_for_selector('.entry:has-text("Autosaved")')
    goto('tasks')
    click('task')
    p.fill('dialog [name=body]','A new task')
    submit()
    assert p.locator('.task').first.is_visible()
    goto('clipboard')
    click('clip')
    p.set_input_files('dialog input[type=file]',{'name':'Å.txt','mimeType':'text/plain','buffer':b'file content'})
    submit()
    assert 'Å.txt' in p.inner_text('main')
    goto('tools')
    click('calc')
    for k in ['2','5','+ 25 % moms']:
        p.get_by_role('button',name=k,exact=True).click()
    assert p.inner_text('output')=='31,25'
    p.keyboard.press('Escape')
    click('snippet')
    p.fill('dialog textarea','Example text')
    submit()
    assert 'Example text' in p.inner_text('.row')
    for w in [320,390,768,930,1360]:
        p.set_viewport_size({'width':w,'height':844})
        for path in ['','notes','tasks','shares','clipboard','shortcuts','tools','admin','search?q=foo']:
            goto(path)
            assert p.evaluate('document.documentElement.scrollWidth <= innerWidth'),(path,w)
            if path=='' and w==390:
                screenshot('mobile')
        goto()
        click('send')
        assert p.evaluate("document.querySelector('dialog').scrollWidth <= document.querySelector('dialog').clientWidth"),w
        p.keyboard.press('Escape')
    p.emulate_media(color_scheme='dark')
    goto()
    screenshot('dark')
    assert not errors,errors
    print('PASS setup, guest link, QR, transfer approval, request, download, autosave, tasks, upload, snippets, VAT and layout sweep')

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as data,sync_playwright() as pw:
        proc=launch(data)
        try:
            browser=pw.chromium.launch(executable_path=os.environ.get('CHROMIUM','/usr/bin/chromium'))
            path=Path(os.environ.get('SCREENSHOTS',data))
            test(browser,path)
        finally:
            proc.terminate()
            proc.wait()
