"""Integration checks for ZIP, device delivery, inbox access and reusable upload requests."""
import io
from urllib.parse import unquote
import json
import sqlite3
import tempfile
import zipfile
from pathlib import Path
from smoke import client, launch, password, post, item, secret


def batch(c, files, status=200, declared=None, **values):
    meta = dict(kind="link", files=declared or len(files), ttl=3600)
    meta.update(values)
    parts = [("meta", (None, json.dumps(meta)))]
    parts.extend(("file", (name, body)) for name, body in files)
    response = c.post("/api/item", files=parts)
    assert response.status_code == status, (response.status_code, response.text[:80])
    if status == 200:
        return response.json()


def run(data):
    sender, target, sibling, guest, other = (client() for _ in range(5))
    post(sender, "auth", "setup", setup=secret, name="owner", password=password)
    post(sender, "account", "user", name="member", password=password, quota=2, cap=1)
    post(other, "auth", "login", name="member", password=password)
    for c in (target, sibling):
        post(c, "auth", "login", name="owner", password=password)
    post(target, "account", "rename", name="Test tablet")
    devices = sender.get("/api/devices").json()["devices"]
    assert len(devices) == 2 and not other.get("/api/devices").json()["devices"]
    device = next(d["id"] for d in devices if "Test tablet" in d["name"])
    assert guest.get("/api/devices").status_code == 403
    assert guest.get("/api/inbox").status_code == 403
    item(other, "device", device=device, body="secret", status=404)
    item(target, "device", device=device, body="secret", status=400)
    transfer = item(sender, "device", device=device, body="For tablet only")
    assert target.get("/api/inbox").json()["count"] == 1
    assert "For tablet only" in target.get("/inbox").text
    for c in (sibling, other, sender, guest):
        assert "For tablet only" not in c.get("/inbox").text
        post(c, "share", "take", key=transfer["key"], status=404)
    assert "For tablet only" not in sibling.get("/shares").text
    assert post(target, "share", "take", key=transfer["key"])["body"] == "For tablet only"
    post(sibling, "share", "dismiss", id=transfer["id"], status=404)
    post(target, "share", "dismiss", id=transfer["id"])
    assert target.get("/api/inbox").json()["count"] == 0
    single = item(sender, "device", device=device, body="Reveal once", once=True)
    assert "Reveal once" not in target.get("/inbox").text
    assert post(target, "share", "take", key=single["key"])["body"] == "Reveal once"
    post(target, "share", "take", key=single["key"], status=404)
    files = [("../../hello.txt", b"first"), ("HELLO.txt", b"second"), ("empty", b""), ("a:b.txt", b"3")]
    delivery = batch(sender, files, kind="device", device=device, once=True)
    ticket = "/download/" + post(target, "share", "take", key=delivery["key"])["download"]
    for c in (guest, other, sibling, sender):
        assert c.get(ticket).status_code == 404
    response = target.get(ticket)
    assert "PocketKit-4.zip" in unquote(response.headers["content-disposition"])
    with zipfile.ZipFile(io.BytesIO(response.content)) as archive:
        assert archive.testzip() is None
        assert archive.namelist() == ["hello.txt", "HELLO (2).txt", "empty", "a_b.txt"]
        assert [archive.read(f) for f in archive.namelist()] == [b for _, b in files]
    assert target.get(ticket).status_code == 404
    print("PASS device isolation, private single-use tickets and safe ZIP names")
    batch(sender, [("large", b"a"*600000), ("large", b"b"*600000)], status=413)
    batch(sender, [("empty", b"")]*101, status=400)
    batch(sender, files, status=400, declared=1)
    batch(sender, files, status=400, declared=5)
    item(sender, body="no permanent public shares", ttl=0, status=400)
    item(sender, "request", once=True, ttl=0, status=400)
    link = item(sender, "request", name="Project A", ttl=0, password="correct")
    item(guest, file=b"bad", key=link["key"], password="bad", status=403)
    for _ in range(2):
        upload = batch(guest, files, key=link["key"], password="correct")
    assert "Project A" in sender.get("/inbox").text
    assert "Project A" not in guest.get("/s/"+link["key"]).text
    assert "Project A" not in other.get("/inbox").text
    assert sender.get("/api/inbox").json()["count"] == 2
    assert guest.get("/clip/"+str(upload["id"])).status_code == 403
    assert other.get("/clip/"+str(upload["id"])).status_code == 404
    post(sender, "share", "revoke", id=link["id"])
    batch(guest, files, key=link["key"], password="correct", status=404)
    assert sender.get("/clip/"+str(upload["id"])).content.startswith(b"PK")
    goodbye = item(sender, "device", device=device, file=b"expires on logout")
    post(target, "account", "logout")
    with sqlite3.connect(Path(data)/"pocketkit.db") as db:
        assert db.execute("SELECT id FROM items WHERE id=?", (goodbye["id"],)).fetchone() is None
        paths={p[0] for p in db.execute("SELECT path FROM items UNION SELECT path FROM trash")}
        assert all(p.name in paths for p in (Path(data)/"files").iterdir())
    assert sender.post("/api/qr",json={"body":"å"*1000}).status_code == 200
    assert sender.post("/api/qr",json={"body":"å"*1200}).status_code == 422
    assert sender.post("/api/qr",json={"body":"2"*3000}).status_code == 200
    print("PASS batch limits, reusable links, revocation, inbox, session cleanup and QR capacity")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as data:
        proc = launch(data)
        try:
            run(data)
        finally:
            proc.terminate()
            proc.wait()
