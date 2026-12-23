-- The run of each process whose readiness check timed out, by its child's
-- pid, so a later service that takes the run over still shows it timed out.
-- The process's next start, stop or exit clears it; removing the process
-- removes it.
CREATE TABLE unready_runs (
    process_id INTEGER PRIMARY KEY REFERENCES processes(id) ON DELETE CASCADE,
    child_pid  INTEGER NOT NULL CHECK (child_pid > 1)
);
