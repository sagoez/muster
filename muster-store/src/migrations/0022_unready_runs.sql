-- The run of each process that has not passed its log readiness check, by its
-- child's pid, so a later service that takes the run over does not count it
-- as ready. Passing the check, a stop or an exit clears it, the next start
-- replaces it, and removing the process removes it.
CREATE TABLE unready_runs (
    process_id INTEGER PRIMARY KEY REFERENCES processes(id) ON DELETE CASCADE,
    child_pid  INTEGER NOT NULL CHECK (child_pid > 1)
);
