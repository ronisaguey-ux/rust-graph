-- Shapes the postgres regression corpus uses that the first grammar did not
-- model. Every statement here parses with zero error nodes; a shape that does
-- not yet is not listed (the corpus audit is what measures the rest).

\set VERBOSITY sqlstate
\d+ pg_class
SELECT pg_relation_size('clean_aborted_self_key') AS before \gset

EXPLAIN (costs off) SELECT max(unique1) FROM tenk1;
EXPLAIN (ANALYZE, VERBOSE, FORMAT JSON) SELECT 1;
EXPLAIN ANALYZE UPDATE t SET a = 1 WHERE b = 2;

SET search_path TO public, pg_catalog;
SET SESSION AUTHORIZATION regress_priv_user;
SET ROLE regress_maintain;
SET max_parallel_maintenance_workers = 4;
RESET ROLE;
RESET max_parallel_maintenance_workers;
SHOW datestyle;

VACUUM FULL FREEZE VERBOSE tenk1;
VACUUM (VERBOSE) t1, t2;
ANALYZE tenk1 (a, b);
REINDEX TABLE pg_index;
CLUSTER t USING i;
CHECKPOINT;
LISTEN notify_async2;
NOTIFY notify_async2, 'payload';
UNLISTEN *;
SAVEPOINT s1;
RELEASE SAVEPOINT s1;
ROLLBACK TO SAVEPOINT s1;
BEGIN ISOLATION LEVEL SERIALIZABLE READ WRITE;
COMMIT AND CHAIN;
DO $$ BEGIN NULL; END $$ LANGUAGE plpgsql;

COPY t (a, b) FROM stdin WITH (FORMAT csv, HEADER);
COPY (SELECT t FROM test1 WHERE id = 1) TO stdout;
COPY t TO PROGRAM 'gzip' WITH (FORMAT binary);
COPY bitwise_test FROM STDIN NULL 'null';

GRANT SELECT (prosrc), INSERT ON TABLE pg_proc TO CURRENT_USER WITH GRANT OPTION;
GRANT r1 TO r2;
REVOKE ALL ON SCHEMA s FROM u CASCADE;

DECLARE c NO SCROLL CURSOR WITH HOLD FOR SELECT * FROM t;
FETCH FORWARD 10 FROM c;
MOVE ABSOLUTE 5 IN c;
CLOSE c;
PREPARE p(int) AS SELECT $1;
EXECUTE p(1);
DEALLOCATE p;

SELECT a @> b, c <@ d, a && b, e #> '{x}', f #>> '{y}', g << 2, h >> 3, i ~* 'z', j !~ 'q'
FROM t;
SELECT a COLLATE "C", ts AT TIME ZONE 'UTC', x IS NOT DISTINCT FROM y, z SIMILAR TO 'x%';
VALUES (1, 2), (3, 4);
WITH data(x) AS (VALUES (1), (2)) SELECT * FROM data;
SELECT * FROM (VALUES (1), (2)) AS v(x);
SELECT sum(a) OVER (PARTITION BY b ORDER BY c ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM t;
SELECT count(*) FILTER (WHERE a > 0) FROM t;
SELECT a FROM t TABLESAMPLE BERNOULLI (10) REPEATABLE (1);

ALTER PUBLICATION testpub SET TABLE t1, t2;
ALTER TYPE insenum ADD VALUE 'x' AFTER 'y';

TRUNCATE t1, t2 RESTART IDENTITY CASCADE;
TABLE t;
SELECT * INTO TABLE n FROM t;
INSERT INTO t AS x (a) OVERRIDING SYSTEM VALUE VALUES (1) ON CONFLICT ON CONSTRAINT k DO NOTHING;
UPDATE t AS x SET a = 1 FROM s WHERE x.id = s.id RETURNING x.*;
DELETE FROM t AS x USING s WHERE x.id = s.id;
MERGE INTO t USING s ON t.id = s.id
    WHEN MATCHED AND t.a > 0 THEN UPDATE SET a = s.a
    WHEN MATCHED THEN DELETE
    WHEN NOT MATCHED BY SOURCE THEN DELETE
    WHEN NOT MATCHED THEN INSERT (id) VALUES (s.id);
COMMENT ON FUNCTION f(int) IS 'x';

SELECT date '1999-01-08', sqrt(float8 '64'), jsonb '{"a": 1}', pg_catalog.int4 '42';
SELECT timestamp with time zone '2001-12-27 04:05:06+08', timestamp(2) without time zone 'now';
SELECT double precision '1.5', character varying(10) 'abc', interval(0) '1 day', '-1 day'::interval;
SELECT POSITION(B'1010' IN B'00001010'), X'FF', E'line1\nline2', U&'d\0061t' AS U&"d\0061t";
SELECT EXTRACT(EPOCH FROM DATE '1970-01-01');
CREATE INDEX idx_with_opts ON t (a) WITH (fillfactor = 50);
CREATE MATERIALIZED VIEW mv_no_data AS SELECT 1 WITH NO DATA;
