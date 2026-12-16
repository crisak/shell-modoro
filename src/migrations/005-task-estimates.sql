ALTER TABLE tasks ADD COLUMN estimate INTEGER CHECK (estimate IS NULL OR (typeof(estimate) = 'integer' AND estimate BETWEEN 1 AND 9999));
ALTER TABLE tasks ADD COLUMN completed_at_ms INTEGER;
CREATE INDEX sessions_completed_focus_task ON sessions(snapshot_task_id) WHERE phase = 'focus' AND outcome = 'completed';
