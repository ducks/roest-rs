CREATE TABLE IF NOT EXISTS roasts(
    id TEXT PRIMARY KEY, summary BLOB NOT NULL, log BLOB NOT NULL,
    points BLOB NOT NULL, normalized TEXT NOT NULL, samples TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS roast_history(
    id TEXT NOT NULL, revision INTEGER NOT NULL, log BLOB NOT NULL,
    points BLOB NOT NULL, archived_at INTEGER NOT NULL, PRIMARY KEY(id,revision)
);
CREATE TABLE IF NOT EXISTS roast_checks(id TEXT PRIMARY KEY, checked_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS refresh_progress(selection BLOB NOT NULL, id TEXT NOT NULL, PRIMARY KEY(selection,id));
CREATE TABLE roast_snapshots(
    id TEXT NOT NULL, revision INTEGER NOT NULL, normalized TEXT NOT NULL,
    samples TEXT NOT NULL, PRIMARY KEY(id,revision)
);
DROP TRIGGER IF EXISTS archive_roast;
CREATE TRIGGER archive_roast BEFORE UPDATE OF log,points,normalized,samples ON roasts
WHEN OLD.log != NEW.log OR OLD.points != NEW.points OR OLD.normalized != NEW.normalized OR OLD.samples != NEW.samples
BEGIN
    INSERT INTO roast_history SELECT OLD.id, COALESCE(MAX(revision),0)+1, OLD.log, OLD.points, unixepoch()
        FROM roast_history WHERE id=OLD.id;
    INSERT INTO roast_snapshots SELECT OLD.id, MAX(revision), OLD.normalized, OLD.samples
        FROM roast_history WHERE id=OLD.id;
    DELETE FROM refresh_progress WHERE id=OLD.id;
END;
INSERT INTO roast_schema VALUES(1);
