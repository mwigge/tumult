-- The reports of step 30 keep whether their file gives the time each was
-- sent. A report to Finansinspektionen gives only its day, and a CSSF file
-- gives one time for all its sections, so such a report keeps the latest
-- time it was sent by, and false here. A report is never called late by a
-- time its file does not give. A version stored before this step reads as
-- given, as it did. Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS submitted_at_given BOOLEAN DEFAULT TRUE;
