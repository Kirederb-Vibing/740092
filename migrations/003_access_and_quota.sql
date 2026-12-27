-- Stop charging for inaccessible items immediately, independent of the file sweep.
DROP VIEW storage;
CREATE VIEW storage AS
 SELECT uid,size AS bytes FROM items WHERE NOT used AND expires>unixepoch()
 UNION ALL SELECT uid,length(CAST(body || title AS BLOB)) FROM notes
 UNION ALL SELECT uid,length(CAST(body || title AS BLOB)) FROM snippets
 UNION ALL SELECT lists.uid,length(CAST(tasks.body AS BLOB)) FROM tasks JOIN lists ON lists.id=tasks.list
 UNION ALL SELECT uid,length(CAST(name AS BLOB)) FROM lists
 UNION ALL SELECT uid,length(CAST(name || url AS BLOB)) FROM shortcuts;

-- Suspend shared lists while their owner is disabled. Preserve membership for reactivation.
DROP VIEW access;
CREATE VIEW access AS
 SELECT id AS list, uid FROM lists
 UNION SELECT m.list,m.uid FROM members m JOIN lists l ON m.list=l.id
 JOIN users u ON u.id=l.uid WHERE NOT u.disabled;
