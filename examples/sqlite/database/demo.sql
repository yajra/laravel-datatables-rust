BEGIN;

CREATE TABLE IF NOT EXISTS users (
    id INT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL
);

INSERT INTO users (id, name)
VALUES
    (3, 'Grace Hopper'),
    (1, 'Ada Lovelace'),
    (2, 'Alan Turing'),
    (4, 'Émilie du Châtelet')
ON CONFLICT(id) DO NOTHING;

COMMIT;
