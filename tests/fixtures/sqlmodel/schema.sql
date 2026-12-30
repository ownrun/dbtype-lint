-- What SQLModel makes for the models in the folder `shop`.
CREATE TABLE app.kids (
    label VARCHAR NOT NULL,
    id SERIAL NOT NULL,
    name VARCHAR(5) NOT NULL,
    PRIMARY KEY (id)
);
CREATE TABLE label (
    title VARCHAR NOT NULL,
    id SERIAL NOT NULL,
    score FLOAT NOT NULL,
    state VARCHAR(9) NOT NULL,
    PRIMARY KEY (id)
);
CREATE TABLE team (
    name VARCHAR(30) NOT NULL,
    id SERIAL NOT NULL,
    label VARCHAR,
    PRIMARY KEY (id)
);
CREATE TYPE state AS ENUM ('NEW', 'PAID');
CREATE TYPE written_state AS ENUM ('new', 'paid');
CREATE TABLE shoporder (
    code VARCHAR(8) NOT NULL,
    created TIMESTAMP WITH TIME ZONE NOT NULL,
    note VARCHAR(20),
    id SERIAL NOT NULL,
    state state NOT NULL,
    written written_state NOT NULL,
    kind VARCHAR(5) NOT NULL,
    source VARCHAR(4) NOT NULL,
    free VARCHAR(5),
    new_name VARCHAR(9) NOT NULL,
    other VARCHAR,
    asked VARCHAR NOT NULL,
    team_id INTEGER,
    PRIMARY KEY (id),
    CONSTRAINT kind CHECK (kind IN ('WEB', 'PHONE')),
    FOREIGN KEY(team_id) REFERENCES team (id)
);
