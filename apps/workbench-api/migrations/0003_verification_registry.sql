PRAGMA foreign_keys = ON;

ALTER TABLE loop_contracts
ADD COLUMN verification_commands_json TEXT NOT NULL DEFAULT '[]';
