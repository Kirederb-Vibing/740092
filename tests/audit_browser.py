"""Small-screen regression checks for editors, sharing, permissions and tools."""
import os
import tempfile
from playwright.sync_api import sync_playwright
from smoke import client, item, launch, password, post, secret, url


def test(browser):
    context = browser.new_context(viewport={"width": 320, "height": 650}, is_mobile=True,
                                  has_touch=True, permissions=["clipboard-read", "clipboard-write"])
    p = context.new_page()
    p.set_default_timeout(5000)
    errors = []
    p.on("pageerror", lambda e: errors.append(str(e)))
    user = "longname"*5

    def go(path):
        p.goto(url + "/" + path)

    def click(action, scope=""):
        p.locator(scope + " [data-do=" + action + "]").first.click()

    def submit(form="dialog form"):
        with p.expect_navigation():
            p.click(form+" .primary")

    def fit():
        assert p.evaluate("""() => {
            const root = document.querySelector("dialog[open]") || document.body;
            return root.scrollWidth <= root.clientWidth &&
                [...root.querySelectorAll('button,a')].every(e => {
                    let {width,height} = e.getBoundingClientRect();
                    return width===0 || (width>=44 && height>=44);
                });
        }"""), p.url

    c = client()
    post(c, 'auth', 'setup', setup=secret, name="admin", password=password)
    go("")
    p.fill("[name=name]","admin")
    p.fill("[name=password]",password)
    submit(".auth")
    p.wait_for_selector(".quick")
    guest = browser.new_page()
    transfer = item(c, 'code',body='Waiting')
    guest.goto(url+'/receive')
    guest.fill('[name=code]',transfer['code'])
    guest.click('button.primary')
    control = guest.inner_text('.number')
    post(c,'share','reject',id=transfer['id'],check=control)
    guest.wait_for_selector('#public [role=status]',timeout=8000)
    guest.click('#public a[href="/receive"]')
    guest.wait_for_selector('[name=code]')
    guest.close()
    print("PASS rejected transfer leaves the waiting screen and allows retry")
    go("admin")
    click("user")
    p.fill("dialog [name=name]",user)
    p.fill("dialog [name=password]",password)
    submit()
    assert user in p.inner_text("#users")
    fit()
    click("disable")
    submit()
    click("enable")
    submit()
    click("limits","#users .row:last-child")
    p.fill("dialog [name=quota]", "4")
    submit()
    assert p.locator("#users .row:last-child").get_attribute("data-quota") == "4"

    go("tasks")
    click("list")
    p.fill("dialog input", "List"*24)
    submit()
    fit()
    click("invite","[data-list]:last-child")
    p.fill("dialog input",user)
    submit()
    click("invite","[data-list]:last-child")
    fit()
    with p.expect_navigation():
        click("remove","dialog")
    click("task","section[data-list]:last-child")
    p.fill("dialog [name=body]", "Task")
    p.fill("dialog [name=deadline]", "2030-10-28")
    p.select_option("dialog [name=priority]", "2")
    submit()
    click("task",".task")
    assert p.input_value("dialog [name=priority]") == "2"
    assert p.input_value("dialog [name=deadline]") == "2030-10-28"
    p.fill("dialog [name=body]", "New text")
    submit()
    with p.expect_navigation():
        click("toggle")
    p.check("#hide-done")
    p.reload()
    assert p.locator(".task").is_hidden()
    p.uncheck("#hide-done")
    assert "New text" in p.inner_text(".task")
    print("PASS mobile admin, list invitations, long names, task edit and saved completion filter")

    post(c,"edit","note",body="\nFirst line")
    go("notes")
    click("note",".row")
    assert p.input_value("dialog textarea") == "\nFirst line"
    p.fill("dialog textarea", "One\nTwo")
    click("sendNote")
    p.wait_for_selector("dialog [name=kind]")
    with p.expect_navigation():
        p.keyboard.press("Escape")
    assert "One" in p.inner_text("main")
    click("note",".row")
    p.fill("dialog textarea","Line A\nLine B")
    click("lines")
    p.wait_for_selector("dialog select[name=list]")
    submit()
    go("tasks")
    assert p.locator(".task").count()==3
    go("notes")
    click("note",".row")
    click("trashNote")
    submit()
    assert p.locator(".row").count()==0
    print("PASS leading newline, autosave before sharing, version refresh, line conversion and deletion")

    go("")
    p.select_option(".quick select","clip")
    p.fill(".quick input","From quick entry")
    submit(".quick")
    go("clipboard")
    click("copy")
    assert p.evaluate("navigator.clipboard.readText()")=="From quick entry"
    with p.expect_navigation():
        click("toNote")
    go("notes")
    assert "From quick entry" in p.inner_text("main")
    go("shortcuts")
    click("shortcut")
    p.fill("dialog [name=title]","Strøm")
    p.fill("dialog [name=url]","https://example.org/")
    p.select_option("dialog [name=icon]","cloud")
    p.check("dialog [name=global]")
    submit()
    click("shortcut",".row")
    assert p.is_checked("dialog [name=global]")
    p.fill("dialog [name=title]","Strøm 2")
    submit()
    assert "Strøm 2" in p.inner_text("main")
    go("tools")
    click("calc")
    for key in ["1","0","+","×","2","="]:
        p.get_by_role("button", name=key,exact=True).click()
    assert p.inner_text("output")=="20"
    for key in ["+","1","0","%","="]:
        p.get_by_role("button", name=key,exact=True).click()
    assert p.inner_text("output")=="22"
    p.keyboard.press("Escape")
    click("snippet")
    p.fill("dialog textarea","\nMultiline")
    submit()
    click("snippet",".row")
    assert p.input_value("dialog textarea")=="\nMultiline"
    p.keyboard.press("Escape")
    click("copy")
    assert p.evaluate("navigator.clipboard.readText()")=="\nMultiline"
    assert not errors,errors
    print("PASS quick entry, clipboard copy, note conversion, shortcut editor, calculator and snippet copy")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as data, sync_playwright() as pw:
        proc = launch(data)
        try:
            browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM","/usr/bin/chromium"))
            test(browser)
            browser.close()
        finally:
            proc.terminate()
            proc.wait()
