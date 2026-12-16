CREATE INDEX sessions_worked_focus_task ON sessions(snapshot_task_id) WHERE phase = 'focus' AND outcome IN ('completed', 'finished_early');
