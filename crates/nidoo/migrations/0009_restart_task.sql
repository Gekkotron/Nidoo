ALTER TABLE hub_restart DROP CONSTRAINT hub_restart_stop_check;
ALTER TABLE hub_restart ADD CONSTRAINT hub_restart_stop_check
    CHECK (stop IN ('first', 'clean', 'unexpected', 'task_failed'));
ALTER TABLE hub_restart ADD COLUMN task text;
