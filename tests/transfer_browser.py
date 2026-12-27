"""Browser-to-browser transfers and QR round-trips. Uses an artificial Chromium camera."""
from pathlib import Path
import os
import subprocess
import tempfile
import zipfile

from playwright.sync_api import sync_playwright
from smoke import client, launch, password, post, secret, url


def test(pw, folder, images):
    errors = []
    executable = os.environ.get("CHROMIUM", "/usr/bin/chromium")
    browser = pw.chromium.launch(executable_path=executable)
    sender = browser.new_page(viewport={"width": 390, "height": 844})
    receiver = browser.new_page()
    guest = browser.new_page()
    for page in [sender, receiver, guest]:
        page.set_default_timeout(7000)
        page.on("pageerror", lambda e: errors.append(str(e)))
    post(client(), "auth", "setup", setup=secret, name="owner", password=password)
    for page in (sender, receiver):
        page.goto(url)
        page.fill("[name=name]", "owner")
        page.fill("[name=password]", password)
        page.click("form .primary")
        page.wait_for_selector(".quick")

    def send(kind):
        sender.goto(url)
        sender.click("[data-do=send]")
        sender.select_option("dialog [name=kind]", kind)

    def transfer():
        sender.click("dialog button[type=submit]")

    def screenshot(name):
        sender.screenshot(path=str(images/(name+".png")))
        assert sender.evaluate("document.documentElement.scrollWidth <= innerWidth")
        assert sender.evaluate("!document.querySelector('dialog[open]') || document.querySelector('dialog').scrollWidth <= document.querySelector('dialog').clientWidth")

    def read_image(data):
        guest.goto(url+"/receive")
        guest.click("[data-do=scan]")
        guest.set_input_files(".qr-file input", {"name":"code.png","mimeType":"image/png","buffer":data})

    def code_image():
        sender.wait_for_selector(".qr img")
        return sender.locator(".qr img").screenshot()

    receiver.goto(url+"/inbox")
    receiver.click("[data-do=rename]")
    receiver.fill("dialog input", "Laptop")
    receiver.click("dialog .primary")
    receiver.wait_for_selector("h2:has-text('Laptop')")
    send("device")
    sender.wait_for_selector("select[name=device] option:has-text('Laptop')",state="attached")
    sender.select_option("select[name=device]",index=1)
    sender.set_input_files(".drop input", [
        {"name": "a.txt", "mimeType": "text/plain", "buffer": b"first"},
        {"name": "b.txt", "mimeType": "text/plain", "buffer": b"second"}])
    screenshot("device")
    transfer()
    sender.wait_for_selector("dialog h2:has-text('Deling oprettet')")
    receiver.wait_for_selector(".delivery",timeout=17000)
    receiver.click(".delivery .entry")
    with receiver.expect_download() as downloaded:
        receiver.click("dialog button[type=submit]")
    with zipfile.ZipFile(downloaded.value.path()) as z:
        assert z.read("a.txt")==b"first" and z.read("b.txt")==b"second"
    print("PASS device selection, live inbox, streamed ZIP")
    sender.goto(url+"/inbox")
    sender.click("[data-do=receive]")
    screenshot("receive")
    sender.click("dialog [data-do=request]")
    sender.fill("dialog [name=name]","Fotos")
    sender.select_option("dialog [name=ttl]","0")
    screenshot("request")
    transfer()
    link=sender.input_value("dialog [name=url]")
    for name in ("One","Two"):
        guest.goto(link)
        guest.set_input_files(".drop input",{"name": name,"mimeType":"text/plain","buffer":b"test"})
        guest.click(".primary")
        guest.wait_for_selector("#public:has-text('Filen er sendt')")
    sender.goto(url+"/inbox")
    assert sender.locator(".delivery:has-text('Fotos')").count()==2
    screenshot("inbox")

    message="Æbler, brød og blåbær"
    writes = []
    sender.on("request", lambda r: writes.append(r.url) if r.url.endswith("/api/item") else None)
    send("qr")
    sender.fill("dialog textarea", message)
    screenshot("qr-form")
    transfer()
    image=code_image()
    screenshot("direct")
    assert sender.locator("dialog .direct").count()==1
    read_image(image)
    assert guest.inner_text("#qr-text pre")==message
    (folder/"qr.png").write_bytes(image)
    video=folder/"qr.y4m"
    subprocess.run(["ffmpeg","-v","error","-loop","1","-i",str(folder/"qr.png"),"-vf","scale=480:480:flags=neighbor,pad=640:480:80:0:color=white","-r","15","-t","1","-pix_fmt","yuv420p",str(video)],check=True)
    camera=pw.chromium.launch(executable_path=executable,args=["--use-fake-device-for-media-stream","--use-fake-ui-for-media-stream","--use-file-for-fake-video-capture="+str(video)])
    cam=camera.new_page()
    cam.goto(url+"/receive")
    cam.click("[data-do=scan]")
    assert cam.inner_text("#qr-text pre",timeout=10000)==message
    camera.close()
    print("PASS direct QR, local image and simulated camera scan")

    send("qr")
    sender.set_input_files(".drop input", {"name":"small.bin","mimeType":"application/octet-stream","buffer":bytes(range(32))})
    transfer()
    read_image(code_image())
    with guest.expect_download() as file:
        guest.click("[data-do=qrFile]")
    assert file.value.path().read_bytes()==bytes(range(32))
    sender.goto(url+"/tools")
    sender.click("[data-do=qr]")
    sender.fill("dialog textarea","https://example.org/street?x=5&y=3")
    transfer()
    read_image(code_image())
    assert guest.inner_text("#qr-text pre")=="https://example.org/street?x=5&y=3"
    assert not writes
    send("qr")
    sender.fill("dialog textarea", "ø"*1300)
    transfer()
    link_image=code_image()
    fallback=sender.input_value("dialog [name=url]")
    assert len(writes)==1 and "for stort" in sender.inner_text("dialog")
    read_image(link_image)
    guest.wait_for_url(fallback)
    guest.click("button.primary")
    assert guest.inner_text("pre")=="ø"*1300
    guest.goto(url+"/receive")
    guest.fill("[name=code]", "https://example.org/s/"+"a"*64)
    guest.click("button.primary")
    guest.wait_for_selector(".toast")
    assert guest.url==url+"/receive"
    guest.fill("[name=code]",fallback)
    guest.click("button.primary")
    guest.wait_for_url(fallback)
    send("qr")
    sender.fill("dialog textarea","Hidden")
    sender.check("dialog [name=once]")
    transfer()
    sender.wait_for_selector("dialog [name=url]")
    assert len(writes)==2
    send("qr")
    sender.fill("dialog textarea","Hidden")
    sender.fill("dialog [name=password]","temporary")
    transfer()
    protected=sender.input_value("dialog [name=url]")
    guest.goto(protected)
    assert "Hidden" not in guest.content()
    guest.fill("[name=password]","temporary")
    guest.click("button.primary")
    assert guest.inner_text("pre")=="Hidden"
    send("link")
    sender.select_option("dialog [name=ttl]","300")
    sender.select_option("dialog [name=kind]", "qr")
    assert sender.input_value("dialog [name=ttl]")=="300"
    sender.fill("dialog textarea","5 minutes")
    transfer()
    sender.wait_for_selector("dialog [name=url]")
    send("qr")
    large=bytes(range(256))*24
    sender.set_input_files(".drop input", {"name":"big.bin","mimeType":"application/octet-stream","buffer":large})
    transfer()
    guest.goto(sender.input_value("dialog [name=url]"))
    with guest.expect_download() as downloaded:
        guest.click("button.primary")
    assert downloaded.value.path().read_bytes()==large
    assert len(writes)==5
    assert not errors,errors
    print("PASS embedded file, URL, overflow link QR, pasted links, foreign URL rejection, password, expiry and single use")
    browser.close()


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as data,sync_playwright() as pw:
        proc=launch(data)
        try:
            test(pw,Path(data),Path(os.environ.get("SCREENSHOTS",data)))
        finally:
            proc.terminate()
            proc.wait()
