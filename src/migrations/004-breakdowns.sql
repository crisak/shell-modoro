ALTER TABLE sessions ADD COLUMN snapshot_task_id INTEGER;
ALTER TABLE sessions ADD COLUMN snapshot_project_id INTEGER;
UPDATE sessions SET snapshot_task_id=task_id, snapshot_project_id=project_id;
ALTER TABLE timer_state ADD COLUMN snapshot_task_id INTEGER;
ALTER TABLE timer_state ADD COLUMN snapshot_project_id INTEGER;
UPDATE timer_state SET snapshot_task_id=task_id, snapshot_project_id=project_id;
CREATE TABLE timer_tags (id INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY(id));
CREATE TABLE session_tags (session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, id INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY(session_id,id));
