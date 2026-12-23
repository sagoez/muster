-- The site of a tracker that has one per customer, such as
-- acme.atlassian.net for Jira; NULL for one with a single address.
ALTER TABLE trackers ADD COLUMN site TEXT CHECK ((kind = 'jira') = (site IS NOT NULL));
