//! The rows of notes, key-value entries, todos, locks, messages and the
//! agents waiting on todos.

mod coordination_rows;
mod lock_rows;
mod mail_rows;
#[cfg(test)]
mod todo_fixtures;
mod waiter_rows;
