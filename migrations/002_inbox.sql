-- Device identifiers are independent of session cookies. Existing logins remain valid.
ALTER TABLE sessions ADD COLUMN device_id TEXT;
ALTER TABLE sessions ADD COLUMN device_name TEXT NOT NULL DEFAULT '';
UPDATE sessions SET device_id=lower(hex(randomblob(16)));
CREATE UNIQUE INDEX session_device ON sessions(device_id);
CREATE INDEX session_owner ON sessions(uid,expires);

ALTER TABLE items ADD COLUMN target_device TEXT;
ALTER TABLE items ADD COLUMN source_device TEXT;
ALTER TABLE items ADD COLUMN request_name TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN sender TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN dismissed INTEGER NOT NULL DEFAULT 0;
UPDATE items SET sender=(SELECT name FROM users WHERE id=items.uid) WHERE kind='user';
CREATE INDEX item_target ON items(target_device);
CREATE TRIGGER forget_device AFTER DELETE ON sessions
BEGIN
 DELETE FROM items WHERE target_device=old.device_id;
END;

-- Each delivery appears once. Request files remain available in the owner's clipboard.
CREATE VIEW deliveries AS
 SELECT *,coalesce(recipient,uid) AS receiver FROM items
 WHERE NOT dismissed AND NOT used AND expires>unixepoch()
 AND (kind='user' OR (kind='clip' AND request_name!=''));
