-- A lane changes as one unit. Derive indexed fields from its serialized state
-- so the columns and the recovery record cannot diverge.
CREATE TABLE lanes (
    key TEXT PRIMARY KEY NOT NULL,
    record TEXT NOT NULL CHECK(json_valid(record) AND key = json_extract(record, '$.key')),
    name TEXT GENERATED ALWAYS AS (json_extract(record, '$.name')) STORED NOT NULL,
    udid TEXT GENERATED ALWAYS AS (json_extract(record, '$.udid')) STORED UNIQUE,
    lease TEXT GENERATED ALWAYS AS (json_extract(record, '$.lease')) STORED NOT NULL UNIQUE,
    phase TEXT GENERATED ALWAYS AS (json_extract(record, '$.phase')) STORED NOT NULL
        CHECK(phase IN ('preparing','ready','idle','recycling','deleting')),
    expires INTEGER GENERATED ALWAYS AS (json_extract(record, '$.expires')) STORED NOT NULL
);
CREATE UNIQUE INDEX active_name ON lanes(name) WHERE phase <> 'idle';
CREATE TABLE operations (
    id INTEGER PRIMARY KEY,
    started_us INTEGER NOT NULL,
    duration_us INTEGER NOT NULL,
    lane TEXT NOT NULL,
    origin TEXT NOT NULL,
    operation TEXT NOT NULL,
    success INTEGER NOT NULL,
    pid INTEGER NOT NULL
);
CREATE INDEX operations_lane ON operations(lane, id);
CREATE TRIGGER limit_history AFTER INSERT ON operations
BEGIN
    DELETE FROM operations WHERE id <= NEW.id - 10000;
END;
PRAGMA user_version = 1;
