CREATE TABLE preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE timer_state (
 singleton INTEGER PRIMARY KEY CHECK(singleton = 1), status TEXT NOT NULL,
 phase TEXT, duration_ms INTEGER, remaining_ms INTEGER, cadence INTEGER,
 task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
 task_name TEXT, project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL, project_name TEXT,
 started_wall_ms INTEGER, segment_wall_ms INTEGER, segment_clock_ms INTEGER, boot_id TEXT,
 accumulated_ms INTEGER NOT NULL DEFAULT 0, interruption TEXT
);
CREATE TABLE sessions (
 id INTEGER PRIMARY KEY AUTOINCREMENT, task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
 project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL, task_name TEXT, project_name TEXT,
 phase TEXT NOT NULL, outcome TEXT NOT NULL, duration_ms INTEGER NOT NULL,
 elapsed_ms INTEGER NOT NULL, started_at_ms INTEGER NOT NULL, ended_at_ms INTEGER NOT NULL
);
CREATE TABLE session_segments (
 id INTEGER PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 started_at_ms INTEGER NOT NULL, ended_at_ms INTEGER NOT NULL
);
CREATE TABLE timer_segments (started_at_ms INTEGER NOT NULL, ended_at_ms INTEGER NOT NULL);
CREATE TABLE notifications (
 id INTEGER PRIMARY KEY AUTOINCREMENT, session_id INTEGER NOT NULL REFERENCES sessions(id),
 channel TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, delivered INTEGER NOT NULL DEFAULT 0,
 last_error TEXT, UNIQUE(session_id, channel)
);
INSERT INTO timer_state(singleton,status) VALUES(1,'idle');
