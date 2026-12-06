-- #87 item C: an optional evidence reference on each transition. Existing
-- rows keep NULL. Additive; an older build refuses the database by version.
ALTER TABLE transitions ADD COLUMN evidence_record_id TEXT;
