//! SQL: the statements a scanner meets in a schema or a migration, and the
//! expressions they hold.
//!
//! Keywords are matched without regard to case: the lexer folds an ASCII word
//! to upper case before the keyword table, so `select` and `SELECT` are one
//! token. Quoted identifiers keep their case; `"user"` is an identifier, not
//! the keyword `USER`.
//!
//! Modelled: `WITH` (plain and recursive, several CTEs, a CTE whose body is a
//! `SELECT` or an `INSERT`/`UPDATE`/`DELETE ... RETURNING`), set operations,
//! joins with aliases and `ON`/`USING`, `CASE`, window functions (`OVER (...)`
//! with `PARTITION BY`, `ORDER BY`, named windows, `ROWS`/`RANGE`/`GROUPS`
//! frames), `FILTER (WHERE ...)`, `RETURNING`, `ON CONFLICT ... DO NOTHING` /
//! `DO UPDATE SET`, `CAST` and the `::` cast, `BETWEEN ... AND`, `IN (...)`,
//! `LIKE`/`ILIKE`, `IS [NOT] NULL`, `INTERVAL`, `EXISTS`,
//! subqueries, table and column constraints (`PRIMARY KEY`, `UNIQUE`,
//! `FOREIGN KEY ... REFERENCES ... ON DELETE CASCADE`, `CHECK`, `DEFAULT`,
//! `NOT NULL`, named `CONSTRAINT`s), `CREATE TABLE`/`VIEW`/`INDEX`/`SCHEMA`/
//! `SEQUENCE`/`TYPE ... AS ENUM`/`EXTENSION`/`FUNCTION`, `ALTER TABLE`,
//! `DROP`, `TRUNCATE`, `COMMENT ON`, `SET`, and the transaction statements.
//!
//! The lexer handles both comment styles, `''` doubling inside a string
//! literal, `$tag$ ... $tag$` strings (so a function body is one token) and
//! `$1`/`?`/`:name` placeholders.
//!
//! What is missing, named here rather than accepted silently:
//!
//! - **Procedural bodies.** A `BEGIN ... END` block of a MySQL or T-SQL
//!   procedure is not a statement list here; only a dollar-quoted body is
//!   accepted, as one string token.
//! - **Types are names plus standard words.** `VARCHAR(255)`, `NUMERIC(10, 2)`,
//!   `DOUBLE PRECISION`, `TIMESTAMP WITH TIME ZONE` and `text[]` are modelled;
//!   an arbitrary dialect type is not.
//! - **`MERGE` and `UPSERT` variants other than `ON CONFLICT`** are not
//!   modelled.

use super::lex;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::Kind;

rust_graph_deep::grammar! { SQL {
    name = "sql";
    lex = lex_sql;

    tokens {
        LPAREN = "(" open parens,
        RPAREN = ")" close parens,
        COMMA = ",",
        SEMI = ";",
        DOT = ".",
        STAR = "*",
        EQ = "=",
        NE = "!=",
        NE2 = "<>",
        LT = "<",
        GT = ">",
        LE = "<=",
        GE = ">=",
        PLUS = "+",
        MINUS = "-",
        SLASH = "/",
        PERCENT = "%",
        CONCAT = "||",
        COLON2 = "::",
        /// `:=`, the named-argument spelling beside `=>`.
        COLON_EQ = ":=",
        /// `:` in an array slice: `a[1:2]`.
        COLON = ":",
        ARROW = "->",
        ARROW2 = "->>",
        /// Any operator word the fixed tokens above do not name: `@>`, `&&`,
        /// `#>`, `<<`, `~*`, `^`, `!`, ... One token, so the grammar needs one
        /// generic infix rule instead of one per operator.
        OP = "operator",
        IDENT = "identifier",
        NUMBER = "number",
        STRING = "string",
        BAD_STRING = "bad_string" bad,
        /// `$1`, `?` or `:name`.
        PLACEHOLDER = "placeholder",
        /// A quoted identifier: `"users"`, `` `users` ``, `[users]`.
        QUOTED_IDENT = "quoted_identifier",
        /// `[]` after a type name.
        ARRAY_SUFFIX = "[]",
        /// `[` and `]` of an array subscript: `a[1]`, `a[1:2]`.
        LBRACKET = "[",
        RBRACKET = "]",

        KW_SELECT = "SELECT",
        KW_DISTINCT = "DISTINCT",
        KW_ALL = "ALL",
        KW_FROM = "FROM",
        KW_WHERE = "WHERE",
        KW_GROUP = "GROUP",
        KW_BY = "BY",
        KW_HAVING = "HAVING",
        KW_ORDER = "ORDER",
        KW_ASC = "ASC",
        KW_DESC = "DESC",
        KW_LIMIT = "LIMIT",
        KW_OFFSET = "OFFSET",
        KW_AS = "AS",
        KW_JOIN = "JOIN",
        KW_INNER = "INNER",
        KW_LEFT = "LEFT",
        KW_RIGHT = "RIGHT",
        KW_FULL = "FULL",
        KW_OUTER = "OUTER",
        KW_CROSS = "CROSS",
        KW_NATURAL = "NATURAL",
        KW_LATERAL = "LATERAL",
        KW_ON = "ON",
        KW_USING = "USING",
        KW_UNION = "UNION",
        KW_INTERSECT = "INTERSECT",
        KW_EXCEPT = "EXCEPT",
        KW_INSERT = "INSERT",
        KW_INTO = "INTO",
        KW_VALUES = "VALUES",
        KW_UPDATE = "UPDATE",
        KW_SET = "SET",
        KW_DELETE = "DELETE",
        KW_CREATE = "CREATE",
        KW_TABLE = "TABLE",
        KW_VIEW = "VIEW",
        KW_INDEX = "INDEX",
        KW_ALTER = "ALTER",
        KW_DROP = "DROP",
        KW_ADD = "ADD",
        KW_COLUMN = "COLUMN",
        KW_RENAME = "RENAME",
        KW_TO = "TO",
        KW_CONCURRENTLY = "CONCURRENTLY",
        KW_PRIMARY = "PRIMARY",
        KW_KEY = "KEY",
        KW_FOREIGN = "FOREIGN",
        KW_REFERENCES = "REFERENCES",
        KW_UNIQUE = "UNIQUE",
        KW_NOT = "NOT",
        KW_NULL = "NULL",
        KW_DEFAULT = "DEFAULT",
        KW_CHECK = "CHECK",
        KW_CONSTRAINT = "CONSTRAINT",
        KW_AND = "AND",
        KW_OR = "OR",
        KW_IN = "IN",
        KW_IS = "IS",
        KW_LIKE = "LIKE",
        KW_ILIKE = "ILIKE",
        KW_BETWEEN = "BETWEEN",
        KW_EXISTS = "EXISTS",
        KW_CASE = "CASE",
        KW_WHEN = "WHEN",
        KW_THEN = "THEN",
        KW_ELSE = "ELSE",
        KW_END = "END",
        KW_CAST = "CAST",
        KW_INTERVAL = "INTERVAL",
        KW_WITH = "WITH",
        KW_RECURSIVE = "RECURSIVE",
        KW_IF = "IF",
        KW_CASCADE = "CASCADE",
        KW_RESTRICT = "RESTRICT",
        KW_TEXT = "TEXT",
        KW_TIME = "TIME",
        KW_ZONE = "ZONE",
        KW_RETURNING = "RETURNING",
        KW_CONFLICT = "CONFLICT",
        KW_DO = "DO",
        KW_NOTHING = "NOTHING",
        KW_OVER = "OVER",
        KW_PARTITION = "PARTITION",
        KW_WINDOW = "WINDOW",
        KW_FILTER = "FILTER",
        KW_ROWS = "ROWS",
        KW_RANGE = "RANGE",
        KW_GROUPS = "GROUPS",
        KW_PRECEDING = "PRECEDING",
        KW_FOLLOWING = "FOLLOWING",
        KW_UNBOUNDED = "UNBOUNDED",
        KW_CURRENT = "CURRENT",
        KW_ROW = "ROW",
        KW_NULLS = "NULLS",
        KW_FIRST = "FIRST",
        KW_LAST = "LAST",
        KW_TRUE = "TRUE",
        KW_FALSE = "FALSE",
        KW_ESCAPE = "ESCAPE",
        KW_ANY = "ANY",
        KW_SOME = "SOME",
        KW_EXTRACT = "EXTRACT",
        KW_ENUM = "ENUM",
        KW_SCHEMA = "SCHEMA",
        KW_SEQUENCE = "SEQUENCE",
        KW_EXTENSION = "EXTENSION",
        KW_TYPE = "TYPE",
        KW_FUNCTION = "FUNCTION",
        KW_PROCEDURE = "PROCEDURE",
        KW_RETURNS = "RETURNS",
        KW_LANGUAGE = "LANGUAGE",
        KW_REPLACE = "REPLACE",
        /// `OR REPLACE` folded into one token, so `CREATE OR REPLACE VIEW` and
        /// `CREATE OR REPLACE FUNCTION` are told apart by their next word.
        OR_REPLACE = "OR REPLACE",
        /// `WITH TIME ZONE` or `WITHOUT TIME ZONE` folded into one token, so
        /// typed literals (`timestamp with time zone '...'`) never collide with
        /// trailing `WITH` clauses (`WITH NO DATA`, `WITH (...)`, `WITH =`).
        WITH_TIME_ZONE = "WITH TIME ZONE",
        KW_TRUNCATE = "TRUNCATE",
        KW_COMMENT = "COMMENT",
        KW_BEGIN = "BEGIN",
        KW_COMMIT = "COMMIT",
        KW_ROLLBACK = "ROLLBACK",
        KW_START = "START",
        KW_TRANSACTION = "TRANSACTION",
        KW_PRECISION = "PRECISION",
        KW_VARYING = "VARYING",
        KW_UNSIGNED = "UNSIGNED",
        KW_SIGNED = "SIGNED",
        KW_AUTOINCREMENT = "AUTOINCREMENT",
        KW_COLLATE = "COLLATE",
        KW_STORED = "STORED",
        KW_GENERATED = "GENERATED",
        KW_ALWAYS = "ALWAYS",
        KW_IDENTITY = "IDENTITY",
        KW_NO = "NO",
        KW_DEFINER = "DEFINER",
        KW_INVOKER = "INVOKER",
        KW_IMMUTABLE = "IMMUTABLE",
        KW_STABLE = "STABLE",
        KW_VOLATILE = "VOLATILE",
        KW_STRICT = "STRICT",
        KW_SECURITY = "SECURITY",
        KW_COST = "COST",
        KW_LOGGED = "LOGGED",
        KW_UNLOGGED = "UNLOGGED",
        KW_TEMP = "TEMP",
        KW_TEMPORARY = "TEMPORARY",
        KW_SESSION = "SESSION",
        KW_LOCAL = "LOCAL",
        KW_OWNED = "OWNED",
        KW_CACHE = "CACHE",
        KW_CYCLE = "CYCLE",
        KW_INCREMENT = "INCREMENT",
        KW_ZEROFILL = "ZEROFILL",
        KW_ACTION = "ACTION",
        KW_STATISTICS = "STATISTICS",
        KW_TABLESPACE = "TABLESPACE",
        KW_AUTHORIZATION = "AUTHORIZATION",
        KW_MATERIALIZED = "MATERIALIZED",
        KW_EXPLAIN = "EXPLAIN",
        KW_RESET = "RESET",
        KW_SHOW = "SHOW",
        KW_SAVEPOINT = "SAVEPOINT",
        KW_RELEASE = "RELEASE",
        KW_REINDEX = "REINDEX",
        KW_VACUUM = "VACUUM",
        KW_ANALYZE = "ANALYZE",
        KW_LISTEN = "LISTEN",
        KW_NOTIFY = "NOTIFY",
        KW_UNLISTEN = "UNLISTEN",
        KW_AT = "AT",
        KW_SIMILAR = "SIMILAR",
        KW_ARRAY = "ARRAY",
        KW_ROLE = "ROLE",
        KW_VERBOSE = "VERBOSE",
        KW_ONLY = "ONLY",
        KW_COPY = "COPY",
        KW_GRANT = "GRANT",
        KW_REVOKE = "REVOKE",
        KW_DECLARE = "DECLARE",
        KW_CURSOR = "CURSOR",
        KW_FETCH = "FETCH",
        KW_MOVE = "MOVE",
        KW_CLOSE = "CLOSE",
        KW_PREPARE = "PREPARE",
        KW_EXECUTE = "EXECUTE",
        KW_DEALLOCATE = "DEALLOCATE",
        KW_MERGE = "MERGE",
        KW_TRIGGER = "TRIGGER",
        KW_POLICY = "POLICY",
        KW_DOMAIN = "DOMAIN",
        KW_AGGREGATE = "AGGREGATE",
        KW_OPERATOR = "OPERATOR",
        KW_ORDINALITY = "ORDINALITY",
        KW_ROLLUP = "ROLLUP",
        KW_CUBE = "CUBE",
        KW_OVERRIDING = "OVERRIDING",
        KW_OF = "OF",
        KW_FOR = "FOR",
        KW_WITHIN = "WITHIN",
        KW_DEFERRABLE = "DEFERRABLE",
        KW_INITIALLY = "INITIALLY",
        KW_EXCLUDE = "EXCLUDE",
        KW_CLUSTER = "CLUSTER",
        KW_CHECKPOINT = "CHECKPOINT",
        KW_ABORT = "ABORT",
        KW_INHERITS = "INHERITS",
        KW_PARALLEL = "PARALLEL",
        KW_RETURN = "RETURN",
        KW_REFRESH = "REFRESH",
        KW_CONVERSION = "CONVERSION",
        KW_PUBLICATION = "PUBLICATION",
        KW_SUBSCRIPTION = "SUBSCRIPTION",
        KW_COLLATION = "COLLATION",
        KW_SERVER = "SERVER",
        KW_DATABASE = "DATABASE",
        KW_USER = "USER",
        KW_EVENT = "EVENT",
        KW_RULE = "RULE",
        KW_PREPARED = "PREPARED",
        KW_WORK = "WORK",
        KW_WITHOUT = "WITHOUT",
        KW_CALL = "CALL",
        KW_LOCK = "LOCK",
        KW_LOAD = "LOAD",
        KW_REASSIGN = "REASSIGN",
        KW_ACCESS = "ACCESS",
        KW_COMPRESSION = "COMPRESSION",
        KW_STORAGE = "STORAGE",
        KW_RESTART = "RESTART",
        KW_CONSTRAINTS = "CONSTRAINTS",
        KW_JSON = "JSON",
        KW_XML = "XML",
    }

    program: (_statement | ";")*,

    _statement: _statement_body [";"],

    _statement_body:
        (
            with_statement
            | select_statement
            | insert_statement
            | update_statement
            | delete_statement
            | create_table_statement
            | create_view_statement
            | create_index_statement
            | create_schema_statement
            | create_sequence_statement
            | create_type_statement
            | create_extension_statement
            | create_function_statement
            | alter_statement
            | drop_statement
            | truncate_statement
            | comment_statement
            | set_statement
            | transaction_statement
            | explain_statement
            | reset_statement
            | show_statement
            | savepoint_statement
            | release_statement
            | reindex_statement
            | vacuum_statement
            | analyze_statement
            | cluster_statement
            | refresh_statement
            | checkpoint_statement
            | listen_statement
            | notify_statement
            | unlisten_statement
            | do_statement
            | values_statement
            | table_statement
            | copy_statement
            | grant_statement
            | revoke_statement
            | declare_statement
            | fetch_statement
            | close_statement
            | prepare_statement
            | execute_statement
            | deallocate_statement
            | merge_statement
            | create_trigger_statement
            | create_policy_statement
            | create_domain_statement
            | create_aggregate_statement
            | create_operator_statement
            | create_cast_statement
            | create_materialized_view_statement
            | create_statistics_statement
            | create_text_search_statement
            | create_foreign_table_statement
            | create_foreign_data_statement
            | create_publication_statement
            | create_subscription_statement
            | create_collation_statement
            | create_conversion_statement
            | create_server_statement
            | create_database_statement
            | create_user_statement
            | create_role_statement
            | create_rule_statement
            | create_event_trigger_statement
            | create_tablespace_statement
            | create_language_statement
            | create_group_statement
            | create_access_method_statement
            | call_statement
            | lock_statement
            | load_statement
            | security_label_statement
            | reassign_statement
        ),

    // ---- statements ----

    with_statement: "WITH" ["RECURSIVE"] (common_table_expression % ",") _with_body,
    _with_body:
        select_statement | values_statement | table_statement | insert_statement | update_statement | delete_statement,
    common_table_expression: _entity [column_list] "AS" [["NOT"] "MATERIALIZED"] cte_body,
    cte_body: "(" (with_statement | select_statement | values_statement | table_statement | insert_statement | update_statement | delete_statement) ")",

    select_statement:
        "SELECT"
        ["DISTINCT" ["ON" column_list] | "ALL"]
        (select_item % ",")
        [into_clause]
        [from_clause]
        [where_clause]
        [group_clause]
        [having_clause]
        [window_clause]
        [set_operator _set_term]
        [order_clause]
        [limit_clause]
        [locking_clause],
    _set_term: select_statement | values_statement | table_statement | paren_expression,
    locking_clause:
        "FOR" ("UPDATE" | "NO" "KEY" "UPDATE" | _entity [_entity])
        ["OF" (table_name % ",")] [_entity [_entity]],
    select_item: "*" | _expression ["AS"] [alias],
    into_clause: "INTO" ["TEMP" | "TEMPORARY" | "UNLOGGED"] ["TABLE"] qualified_entity,
    alias: _entity | "TRUE" | "FALSE" | "CONSTRAINT",
    set_operator: "UNION" ["ALL" | "DISTINCT"] | "INTERSECT" ["ALL" | "DISTINCT"] | "EXCEPT" ["ALL" | "DISTINCT"],

    from_clause: "FROM" (table_reference % ","),
    table_reference:
        table_name [["AS"] alias [alias_columns]] (join_clause)* [tablesample_clause],
    /// The column list after a table alias: names only (`x(a, b)`) or a
    /// definition list (`x(a int, b text)`), decided per item by the token
    /// after the name.
    alias_columns: "(" (column_definition % ",") ")",
    tablesample_clause: _entity tablesample_args [_entity tablesample_args],
    tablesample_args: "(" _expression ")",
    table_name:
        ["ONLY"] ["LATERAL"]
        (qualified_entity [call_arguments] | paren_expression) ["WITH" "ORDINALITY"],
    join_clause:
        ["NATURAL"] [("INNER" | "LEFT" | "RIGHT" | "FULL") ["OUTER"] | "CROSS"] "JOIN" table_name [["AS"] alias] [join_condition],
    join_condition: "ON" _expression | "USING" column_list,

    where_clause: "WHERE" (_expression | "CURRENT" "OF" _entity),
    group_clause: "GROUP" "BY" (group_item % ","),
    group_item:
        "ROLLUP" grouping_parens
        | "CUBE" grouping_parens
        | _expression,
    grouping_parens: "(" [(group_item % ",")] ")",
    having_clause: "HAVING" _expression,
    order_clause: "ORDER" "BY" (order_item % ","),
    order_item: _expression ["ASC" | "DESC" | ("USING" operator_name)] [nulls_order],
    nulls_order: "NULLS" ("FIRST" | "LAST"),
    limit_clause:
        "LIMIT" (_expression | "ALL") ["OFFSET" _expression] [fetch_clause]
        | "OFFSET" _expression [fetch_clause]
        | "FETCH" fetch_clause,
    fetch_clause: _entity [_expression] ("ROW" | "ROWS") ("ONLY" | "WITH" _entity),

    window_clause: "WINDOW" (window_definition % ","),
    window_definition: _entity "AS" window_specification,
    window_specification: "(" [window_name] [window_partition] [window_order] [frame_clause] ")",
    window_name: _entity,
    window_partition: "PARTITION" "BY" (_expression % ","),
    window_order: "ORDER" "BY" (order_item % ","),
    frame_clause:
        frame_unit ("BETWEEN" frame_bound "AND" frame_bound | frame_bound) [frame_exclusion],
    frame_exclusion: "EXCLUDE" ("CURRENT" "ROW" | "GROUP" | "NO" _entity | _entity),
    frame_unit: "ROWS" | "RANGE" | "GROUPS",
    frame_bound: "UNBOUNDED" ("PRECEDING" | "FOLLOWING") | "CURRENT" "ROW" | _expression@addition ("PRECEDING" | "FOLLOWING"),

    insert_statement:
        "INSERT" "INTO" table_name [["AS"] alias] [column_list] ["OVERRIDING" _entity _entity]
        (_insert_body)
        [on_conflict_clause] [returning_clause],
    _insert_body:
        "VALUES" (value_row % ",") | "DEFAULT" "VALUES" | select_statement | with_statement
        | table_statement,
    value_row: "(" (_expression % ",") ")",
    on_conflict_clause:
        "ON" "CONFLICT" [conflict_target] ["WHERE" _expression] "DO" conflict_action,
    conflict_target: conflict_columns | "ON" "CONSTRAINT" _entity,
    conflict_columns: "(" (_expression % ",") ")",
    conflict_action: "NOTHING" | "UPDATE" "SET" (assignment % ",") ["WHERE" _expression],

    update_statement: "UPDATE" table_reference "SET" (assignment % ",") [from_clause] [where_clause] [returning_clause],
    assignment: (column_ref | column_list) "=" _expression,
    column_ref: _column (subscript_body | "." _column)*,
    delete_statement: "DELETE" "FROM" table_reference [using_clause] [where_clause] [returning_clause],
    using_clause: "USING" (table_reference % ","),
    returning_clause: "RETURNING" (returning_item % ","),
    returning_item: "*" | _expression ["AS"] [alias],

    create_table_statement:
        "CREATE" ["TEMP" | "TEMPORARY" | "UNLOGGED"] "TABLE" ["IF" "NOT" "EXISTS"] qualified_entity
        [
            "PARTITION" "OF" qualified_entity [table_body]
            [("FOR" "VALUES" partition_bound | "DEFAULT")] [partition_by]
            | "OF" (qualified_entity | "NOTHING") [table_body]
            | table_body [partition_by] [inherits_clause] [create_table_tail]
              ["AS" (select_statement | with_statement | values_statement | table_statement) ["WITH" ["NO"] _entity]]
            | [partition_by] [inherits_clause] [create_table_tail]
              "AS" (select_statement | with_statement | values_statement | table_statement) ["WITH" ["NO"] _entity]
        ],
    partition_by: "PARTITION" "BY" _entity partition_values,
    partition_values: "(" (partition_key_item % ",") ")",
    partition_key_item: _expression [_entity],
    partition_bound:
        "IN" partition_values
        | "FROM" partition_values "TO" partition_values
        | "WITH" storage_params,
    inherits_clause: "INHERITS" parent_list,
    parent_list: "(" (table_name % ",") ")",
    create_table_tail:
        ["WITH" storage_params]
        ["ON" "COMMIT" ("DELETE" | "DROP" | _entity) [_entity]]
        ["TABLESPACE" _entity] ["USING" _entity],
    storage_params: "(" (vacuum_option % ",") ")",
    table_body: "(" (table_item % ",") ")",
    table_item: column_definition | table_constraint | like_clause,
    like_clause: "LIKE" table_name (_entity ["ALL" | _entity])*,
    table_constraint:
        ["CONSTRAINT" _entity]
        (
            "PRIMARY" "KEY" column_list
            | "UNIQUE" ["NULLS" "NOT" "DISTINCT"] column_list
            | "FOREIGN" "KEY" column_list "REFERENCES" qualified_entity [column_list] (referential_action)*
            | "EXCLUDE" ["USING" _entity] exclusion_list [where_clause]
            | "CHECK" check_body
            | "NOT" "NULL" _column
        ) constraint_attrs,
    constraint_attrs:
        (["NOT"] "DEFERRABLE" ["INITIALLY" _entity] | "INITIALLY" _entity | "NO" _entity | "NOT" _entity | _entity)*,
    exclusion_list: "(" (exclusion_item % ",") ")",
    exclusion_item: _expression "WITH" operator_name,
    column_definition: _column ["WITH" _entity] [data_type] (column_constraint)*,
    column_constraint:
        "PRIMARY" "KEY" ["AUTOINCREMENT"]
        | "NOT" "NULL" ["NO" _entity]
        | "NULL"
        | "UNIQUE" ["NULLS" ["NOT"] "DISTINCT"] [IDENT | &("NOT" IDENT) "NOT" IDENT]
        | "REFERENCES" qualified_entity [column_list] (referential_action)*
        | "DEFAULT" _expression
        | "CHECK" check_body constraint_attrs
        | "COLLATE" _entity
        | "COMPRESSION" _entity
        | "STORAGE" _entity
        | "GENERATED" ("ALWAYS" | "BY" "DEFAULT") "AS"
          ("IDENTITY" [identity_options] | generated_expr _entity)
        | "CONSTRAINT" _entity
        | "DEFERRABLE" ["INITIALLY" _entity]
        | "NOT" "DEFERRABLE" ["INITIALLY" _entity],
    referential_action:
        "ON" ("DELETE" | "UPDATE") ("CASCADE" | "RESTRICT" | "NO" "ACTION" | "SET" "NULL" | "SET" "DEFAULT"),
    check_body: "(" _expression ")",
    identity_options: "(" ((identity_option)*) ")",
    identity_option:
        "START" ["WITH"] [MINUS] NUMBER
        | "NO" _entity
        | "AS" data_type
        | _entity ["BY" | "WITH" | "="] [_explain_option_value],
    generated_expr: "(" _expression ")",

    data_type: _type_name ("." _type_name)* (_type_word | type_arguments)* [array_suffixes],
    _type_name: IDENT | QUOTED_IDENT | "TEXT" | "INTERVAL" | "TIME" | "JSON" | "XML",
    _type_word:
        WITH_TIME_ZONE
        | "PRECISION" | "VARYING" | "UNSIGNED" | "SIGNED" | "ZEROFILL",
    type_arguments: "(" (NUMBER % ",") ")",
    array_suffixes: ARRAY_SUFFIX [array_suffixes],

    create_view_statement:
        "CREATE" [OR_REPLACE] ["TEMP" | "TEMPORARY"] ["RECURSIVE"] "VIEW" ["IF" "NOT" "EXISTS"] qualified_entity [column_list]
        ["WITH" storage_params]
        "AS" (select_statement | with_statement | values_statement | table_statement)
        ["WITH" [_entity] "CHECK" _entity],
    create_index_statement:
        "CREATE" ["UNIQUE"] "INDEX" ["CONCURRENTLY"] ["IF" "NOT" "EXISTS"] [_entity] "ON" ["ONLY"] qualified_entity ["USING" _entity]
        index_column_list [_entity column_list] ["NULLS" "NOT" "DISTINCT"]
        ["WITH" storage_params] ["TABLESPACE" _entity] [where_clause],
    index_column_list: "(" (index_item % ",") ")",
    index_item: _expression ["ASC" | "DESC"] [_entity [call_arguments]] [nulls_order],

    create_schema_statement:
        "CREATE" "SCHEMA" ["IF" "NOT" "EXISTS"]
        _entity [_entity [_entity]]
        (_statement_body)*,
    create_sequence_statement:
        "CREATE" ["TEMP" | "TEMPORARY" | "UNLOGGED"] "SEQUENCE" ["IF" "NOT" "EXISTS"] qualified_entity (sequence_option)*,
    sequence_option:
        "START" ["WITH"] [MINUS] NUMBER
        | "AS" data_type
        | "NO" _entity
        | _entity ["BY" | "WITH"] [[MINUS] NUMBER | qualified_entity],
    create_type_statement:
        "CREATE" "TYPE" qualified_entity
        ["AS" ("ENUM" enum_values | "RANGE" range_options | table_body) | range_options],
    range_options: "(" (vacuum_option % ",") ")",
    enum_values: "(" (STRING % ",") ")",
    create_extension_statement:
        "CREATE" "EXTENSION" ["IF" "NOT" "EXISTS"] _entity
        ["WITH" ["SCHEMA" _entity] [_entity STRING] ["FROM" _entity]] ["CASCADE"],
    create_function_statement:
        "CREATE" [OR_REPLACE] ("FUNCTION" | "PROCEDURE") qualified_entity [function_parameters]
        (function_body_atomic | function_loose_word)*,
    /// A parameter list is not a call: it holds `name type [DEFAULT expr]`,
    /// `OUT`/`INOUT` modes and types with their own parens. Read loosely inside
    /// the parens; nothing follows it that a word could be mistaken for.
    function_parameters: "(" (parameter_word)* ")",
    parameter_word:
        _entity | NUMBER | STRING | "," | "." | "=" | ARRAY_SUFFIX | MINUS | PLUS
        | "DEFAULT" | "IN" | "TABLE" | WITH_TIME_ZONE
        | "INTERVAL" | "NOT" | "NULL" | "TRUE" | "FALSE" | "ANY" | "ARRAY"
        | "ALL" | "ORDER" | "BY" | STAR
        | parameter_parens,
    parameter_parens: "(" (parameter_word)* ")",
    function_loose_word:
        _entity | STRING | NUMBER | "," | "." | "=" | ARRAY_SUFFIX | COLON2
        | PLUS | MINUS | STAR | SLASH | PERCENT | CONCAT | NE | NE2 | LT | GT | LE | GE | OP
        | ARROW | ARROW2 | LBRACKET | RBRACKET | PLACEHOLDER | function_parens
        | "RETURNS" | "TABLE" | "TRIGGER" | "SET" | "TO" | "FROM" | "CURRENT" | "AS" | "NOT" | "NULL"
        | "ON" | "DEFINER" | "INVOKER" | "WINDOW" | "COST" | WITH_TIME_ZONE
        | "INTERVAL" | "TRUE" | "FALSE" | "DEFAULT" | "IN"
        | "SELECT" | "VALUES" | "WHERE" | "AND" | "OR" | "IS" | "CASE" | "WHEN" | "THEN" | "ELSE" | "END"
        | "ORDER" | "BY" | "GROUP" | "HAVING" | "LIMIT" | "OFFSET" | "DISTINCT" | "ALL" | "ANY" | "ARRAY"
        | "CAST" | "EXISTS" | "UNION" | "INTERSECT" | "EXCEPT" | "INTO" | "OVER" | "PARTITION" | "FILTER"
        | "COLLATE" | "AT" | "ZONE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS"
        | "USING" | "WITH" | "RECURSIVE" | "LIKE" | "ILIKE" | "BETWEEN" | "INSERT" | "UPDATE" | "DELETE"
        | "RETURNING" | "DO" | "NOTHING" | "RESET" | "SHOW",
    function_parens: "(" (function_loose_word)* ")",
    function_body_atomic: "BEGIN" _entity ((_statement_body [";"])*) "END",

    alter_statement:
        "ALTER" "TABLE" ["IF" "EXISTS"] ["ONLY"] qualified_entity
        [(alter_action % ",")] alter_post_action_tail
        | "ALTER" (alter_target_word)+ alter_loose_tail,
    alter_target_word:
        _entity | operator_name
        | "FUNCTION" | "PROCEDURE"
        | "DOMAIN" | "AGGREGATE" | "TRIGGER" | "POLICY"
        | "DEFAULT" | "GROUP" | "FOREIGN"
        | "OPERATOR" | "ALL",
    /// After an ALTER TABLE action: the words an action cannot start with, so
    /// the optional action list and this tail never compete for one token.
    alter_post_action_tail: (alter_word_after_action)*,
    alter_word_after_action:
        _entity | NUMBER | STRING | "," | alter_parens | COLON2 | "." | ARRAY_SUFFIX
        | "TRUE" | "FALSE" | "AS" | operator_name
        | "TABLE" | "TO" | "USING" | "VALUES" | "IN" | "ON" | "PARTITION"
        | "NO" | "NOT" | "IF" | "EXISTS" | "DEFAULT" | "BY" | "WITH" | "FROM"
        | "CASCADE" | "RESTRICT" | "CONCURRENTLY" | "DEFERRABLE" | "INITIALLY"
        | "COLUMN" | "CONSTRAINT"
        | "RESET" | "SELECT" | "UPDATE" | "DELETE"
        | "INSERT" | "FULL" | "NATURAL" | "CROSS" | "INNER" | "LEFT" | "RIGHT" | "OUTER" | "JOIN",
    alter_loose_tail: (alter_word)*,
    alter_parens: "(" (alter_word)* ")",
    alter_word:
        _entity | NUMBER | STRING | "," | alter_parens | COLON2 | "." | ARRAY_SUFFIX
        | "TRUE" | "FALSE" | "AS" | operator_name
        | "TABLE" | "SET" | "ADD" | "DROP" | "ALTER" | "RENAME" | "TO"
        | "USING" | "VALUES" | "IN" | "ON" | "PARTITION"
        | "NO" | "NOT" | "IF" | "EXISTS" | "DEFAULT" | "BY" | "WITH" | "FROM"
        | "CASCADE" | "RESTRICT" | "CONCURRENTLY" | "DEFERRABLE" | "INITIALLY"
        | "COLUMN" | "CONSTRAINT"
        | "RESET" | "SELECT" | "UPDATE" | "DELETE"
        | "INSERT" | "FULL" | "NATURAL" | "CROSS" | "INNER" | "LEFT" | "RIGHT" | "OUTER" | "JOIN",
    alter_action:
        add_column_action
        | add_constraint_action
        | drop_constraint_action
        | drop_column_action
        | rename_column_action
        | rename_object_action
        | alter_column_action
        | alter_constraint_action
        | set_action,
    add_column_action: "ADD" ["COLUMN"] ["IF" "NOT" "EXISTS"] column_definition,
    add_constraint_action: "ADD" table_constraint,
    drop_constraint_action: "DROP" "CONSTRAINT" ["IF" "EXISTS"] _entity ["CASCADE" | "RESTRICT"],
    drop_column_action: "DROP" ["COLUMN"] ["IF" "EXISTS"] _column ["CASCADE" | "RESTRICT"],
    rename_column_action: "RENAME" ["COLUMN"] _column "TO" _column,
    rename_object_action: "RENAME" "TO" _entity,
    alter_column_action:
        "ALTER" ["COLUMN"] _column
        ("SET" ("DEFAULT" _expression | "NOT" "NULL" | "TYPE" data_type ["USING" _expression] | "STATISTICS" [MINUS] NUMBER
                | "STORAGE" _entity | "COMPRESSION" _entity
                | "GENERATED" ("ALWAYS" | "BY" "DEFAULT")
                | IDENT "TYPE" data_type ["USING" _expression]
                | storage_params)
            | "TYPE" data_type ["USING" _expression]
            | "ADD" "GENERATED" ("ALWAYS" | "BY" "DEFAULT") "AS" "IDENTITY" [identity_options]
            | "RESTART" [["WITH"] [MINUS] NUMBER]
            | "DROP" ("DEFAULT" | "NOT" "NULL" | "IDENTITY" ["IF" "EXISTS"] | IDENT ["IF" "EXISTS"])),
    alter_constraint_action:
        "ALTER" "CONSTRAINT" _entity constraint_attrs,
    set_action: "SET" ("SCHEMA" _entity | "TABLESPACE" _entity | "LOGGED" | "UNLOGGED" | storage_params),

    drop_statement:
        "DROP" "OWNED" "BY" role_list ["CASCADE" | "RESTRICT"]
        | "DROP" "CAST" ["IF" "EXISTS"] drop_cast_target ["CASCADE" | "RESTRICT"]
        | "DROP" "OPERATOR"
          (
              &(_entity ("IF" | _entity)) _entity ["IF" "EXISTS"] qualified_entity "USING" _entity
              | ["IF" "EXISTS"] qualified_operator_name function_parameters ("," qualified_operator_name function_parameters)*
          ) ["CASCADE" | "RESTRICT"]
        | "DROP" drop_object_kind ["IF" "EXISTS"] ((qualified_entity [function_parameters]) % ",")
          ["CASCADE" | "RESTRICT"] (drop_tail)*,
    drop_object_kind:
        "TABLE"
        | "MATERIALIZED" "VIEW"
        | "VIEW"
        | "INDEX" ["CONCURRENTLY"]
        | "SEQUENCE"
        | "SCHEMA"
        | "TYPE"
        | "DOMAIN"
        | "EXTENSION"
        | "FUNCTION"
        | "PROCEDURE"
        | "AGGREGATE"
        | "EVENT" "TRIGGER"
        | "TRIGGER"
        | "POLICY"
        | "RULE"
        | "ROLE"
        | "USER" [_entity]
        | "GROUP"
        | "DATABASE"
        | "TABLESPACE"
        | "SERVER"
        | "PUBLICATION"
        | "SUBSCRIPTION"
        | "COLLATION"
        | "CONVERSION"
        | "LANGUAGE"
        | "STATISTICS"
        | "FOREIGN" ("TABLE" | _entity _entity)
        | "TEXT" _entity _entity
        | "ACCESS" _entity,
    qualified_operator_name: [_entity "."] operator_name,
    drop_tail: "ON" table_name | "USING" _entity | "FROM" _entity | drop_cast_target,
    drop_cast_target: "(" data_type "AS" data_type ")",
    cast_targets: "(" data_type "AS" data_type ")",
    truncate_statement:
        "TRUNCATE" ["TABLE"] (table_name % ",") [_entity "IDENTITY"] ["CASCADE" | "RESTRICT"],
    comment_statement: "COMMENT" "ON" comment_object "IS" (STRING | "NULL"),
    comment_object: (comment_word)+,
    comment_parens: "(" (comment_word)* ")",
    comment_word:
        _entity | "." | "," | comment_parens | operator_name | ARRAY_SUFFIX
        | "ON" | "COLUMN" | "CONSTRAINT" | "FUNCTION"
        | "DOMAIN" | "TRIGGER" | "POLICY"
        | "AGGREGATE" | "OPERATOR" | "CAST"
        | "FOREIGN" | "TABLE" | "PROCEDURE"
        | "DEFAULT" | "AS" | "RULE" | NUMBER,
    set_statement:
        "SET"
        (
            "TIME" "ZONE" _expression
            | "ROLE" (_entity | STRING)
            | "CONSTRAINTS" ("ALL" | qualified_entity ("," qualified_entity)*) _entity
            | "XML" _entity _entity
            | "SESSION" "AUTHORIZATION" (_entity | STRING | "DEFAULT")
            | "SESSION" _entity "AS" "TRANSACTION" (_entity | STRING)*
            | ("SESSION" | "LOCAL") qualified_entity ("=" | "TO") (set_value % ",")
            | column_list "=" _expression
            | "TRANSACTION" (_entity | STRING)*
            | qualified_entity
              (
                  "=" (set_value % ",")
                  | "TO" (set_value % ",")
                  | "FROM" "CURRENT"
              )
        ),
    transaction_statement:
        "BEGIN" ["WORK" | "TRANSACTION"] [transaction_modes]
        | "START" "TRANSACTION" [transaction_modes]
        | ("COMMIT" | "END") ["WORK" | "TRANSACTION"] [transaction_modes]
          ["AND" ["NO"] _entity] ["PREPARED" STRING]
        | "ROLLBACK" ["WORK" | "TRANSACTION"] ["TO" ["SAVEPOINT"] _entity] [transaction_modes]
          ["AND" ["NO"] _entity] ["PREPARED" STRING]
        | "ABORT" ["WORK" | "TRANSACTION"] [transaction_modes] ["AND" ["NO"] _entity]
        | "PREPARE" "TRANSACTION" STRING,
    /// The isolation level, access mode and deferrability words of a
    /// transaction header, kept loose: they are identifiers, and their exact
    /// spelling is a runtime concern, not a parse one.
    transaction_modes: _entity+ ("," _entity+)*,
    /// A SET value is an expression or the bare switch word: `ON` is a keyword,
    /// not a name, so it needs its own alternative (`SET enable_seqscan ON`).
    set_value: _expression | "ON",

    explain_statement: "EXPLAIN" explain_option* _statement_body,
    explain_option:
        "ANALYZE"
        | "VERBOSE"
        | explain_options,
    explain_options: "(" (explain_option_item % ",") ")",
    explain_option_item: (_entity | "ANALYZE" | "VERBOSE") [_explain_option_value],
    _explain_option_value: _entity | NUMBER | STRING | "TRUE" | "FALSE" | "ON" | "DEFAULT" | (MINUS NUMBER),

    reset_statement: "RESET" (qualified_entity | "ALL") [_entity | "ZONE"],
    show_statement: "SHOW" ("ALL" | "TRANSACTION" (_entity)* | qualified_entity ["ZONE"]),

    savepoint_statement: "SAVEPOINT" _entity,
    release_statement: "RELEASE" ["SAVEPOINT"] _entity,

    reindex_statement: "REINDEX" [storage_params] (reindex_word)*,
    reindex_word: _entity | "." | "TABLE" | "CONCURRENTLY",

    vacuum_statement: "VACUUM" [storage_params] (vacuum_word)*,
    /// A word of a maintenance command's tail: legacy options (`FULL FREEZE
    /// VERBOSE ANALYZE`) and table names interleave, and the tail ends at `;`,
    /// so one loose loop reads both without a keyword for every option.
    vacuum_word:
        "," | "ANALYZE" | "FULL" | "VERBOSE"
        | _entity [NUMBER | STRING | storage_params],
    vacuum_option: (_entity | "ANALYZE" | "FULL" | "VERBOSE") ["="] [_explain_option_value],
    analyze_statement: "ANALYZE" [storage_params] [maintenance_table_list],
    maintenance_table_list: (table_reference [column_list]) % ",",

    refresh_statement:
        "REFRESH" "MATERIALIZED" "VIEW" ["CONCURRENTLY"] table_name [["WITH"] ["NO"] _entity],

    cluster_statement:
        "CLUSTER" [storage_params] [["VERBOSE"] _entity ["USING" _entity]],
    checkpoint_statement: "CHECKPOINT",

    listen_statement: "LISTEN" _entity,
    notify_statement: "NOTIFY" _entity ["," STRING],
    unlisten_statement: "UNLISTEN" (_entity | "*"),
    do_statement: "DO" ["LANGUAGE" _entity] STRING ["LANGUAGE" _entity],

    values_statement:
        "VALUES" (value_row % ",") [set_operator _set_term]
        [order_clause] [limit_clause],

    table_statement:
        "TABLE" ["ONLY"] table_name [set_operator _set_term] [order_clause] [limit_clause],

    copy_statement:
        "COPY" copy_source [column_list] ("FROM" | "TO") copy_target [copy_options] [where_clause],
    copy_source: _entity | copy_query,
    copy_query: "(" _statement_body ")",
    copy_target: STRING | PLACEHOLDER | _entity [STRING],
    copy_options: ["WITH"] ["USING"] [copy_option_list] (copy_option)*,
    copy_option_list: "(" (copy_option % ",") ")",
    copy_option: (_entity | "NULL" | "ESCAPE") ["AS"] [_explain_option_value | column_list | "*"],

    grant_statement:
        "GRANT" (grant_privilege % ",") ["ON" grant_objects] "TO" role_list [grant_options] [granted_by],
    grant_privilege: grant_privilege_word [column_list | _entity],
    grant_privilege_word:
        _entity | "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "TRUNCATE" | "REFERENCES"
        | "TRIGGER" | "EXECUTE" | "ALL" | "CREATE",
    grant_objects: (grant_object_word)*,
    grant_object_word:
        _entity | NUMBER | "," | "." | "TABLE" | "FUNCTION" | "PROCEDURE" | "ALL" | "IN" | "FOREIGN"
        | "DOMAIN" | function_parameters,
    role_list: role_name % ",",
    role_name: "CURRENT" [_entity] | "SESSION" [_entity] | "GROUP" _entity | plain_entity,
    plain_entity: IDENT | QUOTED_IDENT,
    grant_options: "WITH" (grant_option % ","),
    grant_option: ("GRANT" | "SET" | _entity) [_entity],
    granted_by: _entity "BY" role_name,

    revoke_statement:
        "REVOKE" [("GRANT" | _entity) _entity "FOR"] (grant_privilege % ",") ["ON" grant_objects] "FROM" role_list
        [granted_by] ["CASCADE" | "RESTRICT"],

    declare_statement:
        "DECLARE" _entity ("NO" | _entity)* "CURSOR" [("WITH" | "WITHOUT") _entity] "FOR" declare_body,
    declare_body:
        select_statement | values_statement | with_statement | insert_statement | update_statement
        | delete_statement | table_statement,
    fetch_statement: ("FETCH" | "MOVE") fetch_direction ["FROM" | "IN"] _entity,
    fetch_direction: ("ALL" | _entity)* [MINUS] [NUMBER],
    close_statement: "CLOSE" (_entity | "ALL"),

    prepare_statement: "PREPARE" _entity [call_arguments] "AS" _statement_body,
    execute_statement: "EXECUTE" _entity [call_arguments],
    deallocate_statement: "DEALLOCATE" ["PREPARE"] (_entity | "ALL"),

    merge_statement:
        "MERGE" "INTO" table_reference "USING" table_reference "ON" _expression (merge_when)+ [returning_clause],
    merge_when: "WHEN" ["NOT"] _entity ["BY" _entity] ["AND" _expression] "THEN" merge_action,
    merge_action:
        "UPDATE" "SET" (assignment % ",") [where_clause]
        | "DELETE"
        | "INSERT" [column_list] ["OVERRIDING" _entity _entity] _insert_body
        | "DO" "NOTHING",

    create_trigger_statement:
        "CREATE" [OR_REPLACE] ["CONSTRAINT"] "TRIGGER" _entity trigger_word* "EXECUTE" ("FUNCTION" | "PROCEDURE") qualified_entity call_arguments,
    trigger_word:
        "INSERT" | "UPDATE" | "DELETE" | "TRUNCATE" | "OR" | "ON" | "TABLE"
        | "AS" | "USING" | "SET" | "WITH" | "BY" | "FROM" | "IN" | "NOT" | "NULL"
        | "DEFAULT" | "ADD" | "DROP" | "WHERE" | "THEN" | "AND" | "IS" | "TRUE" | "FALSE" | "WHEN"
        | "OPERATOR" | "FUNCTION" | "PROCEDURE" | "JOIN"
        | "," | "." | NUMBER | STRING
        | trigger_when
        | _entity,
    trigger_when: "(" _expression ")",

    create_policy_statement: "CREATE" "POLICY" _entity "ON" table_name policy_word*,
    policy_word:
        policy_check | "," | "AS" | "TO" | "USING" | "WITH" | "CHECK" | "ALL"
        | "SELECT" | "INSERT" | "UPDATE" | "DELETE"
        | _entity,
    policy_check: "(" _expression ")",

    create_domain_statement:
        "CREATE" "DOMAIN" qualified_entity ["AS"] data_type (domain_constraint)*,
    domain_constraint:
        ["CONSTRAINT" _entity]
        ("CHECK" check_body | "NOT" "NULL" | "NULL" | "DEFAULT" _expression | "COLLATE" _entity),

    create_aggregate_statement:
        "CREATE" [OR_REPLACE] "AGGREGATE" qualified_entity [function_parameters] aggregate_options,
    aggregate_option: (_entity | "FUNCTION" | "PROCEDURE" | "RESTRICT" | "JOIN") ["=" operator_option_value],
    operator_option_value:
        &(operator_name ("," | ")") | _entity "." operator_name) qualified_operator_name
        | _expression [data_type],
    aggregate_options: "(" (aggregate_option % ",") ")",

    create_operator_statement:
        "CREATE" "OPERATOR"
        (
            &(_entity _entity) _entity qualified_entity (trigger_word | operator_name)*
            | qualified_operator_name operator_options
        ),
    operator_options: "(" (operator_option % ",") ")",
    operator_option:
        (_entity | "FUNCTION" | "PROCEDURE" | "RESTRICT" | "JOIN")
        ["=" operator_opt_value],
    operator_opt_value:
        operator_name
        | &(_entity "." operator_name) _entity "." operator_name
        | qualified_entity [data_type]
        | NUMBER | STRING | "TRUE" | "FALSE",
    create_cast_statement:
        "CREATE" "CAST" cast_targets
        [("WITH" ("FUNCTION" qualified_entity [call_arguments] | _entity) | _entity "FUNCTION")]
        ["AS" _entity],

    create_materialized_view_statement:
        "CREATE" "MATERIALIZED" "VIEW" ["IF" "NOT" "EXISTS"] qualified_entity [column_list]
        ["USING" _entity] ["WITH" storage_params]
        "AS" (select_statement | with_statement | values_statement | table_statement) ["WITH" ["NO"] _entity],

    create_statistics_statement:
        "CREATE" "STATISTICS" ["IF" "NOT" "EXISTS"] qualified_entity [storage_params]
        ["ON" (_expression % ",")] ["FROM" (table_reference % ",")],

    create_foreign_table_statement:
        "CREATE" "FOREIGN" "TABLE" ["IF" "NOT" "EXISTS"] qualified_entity (foreign_table_word)*,
    create_foreign_data_statement:
        "CREATE" "FOREIGN" _entity _entity _entity create_tail,
    foreign_table_word:
        _entity | STRING | NUMBER | "," | "." | table_body
        | "PARTITION" | "VALUES" | "IN" | "DEFAULT"
        | "WITH" | "NOT" | "NULL" | "ON" | "COMMIT" | "DROP",

    create_text_search_statement:
        "CREATE" "TEXT" _entity _entity qualified_entity text_search_body,
    text_search_body: "(" (text_search_item*) ")",
    text_search_item: _entity | STRING | NUMBER | "," | "=" | "." | "COPY" | text_search_body,

    /// The long tail of a CREATE the specific rules do not model: one object
    /// kind word, then everything up to the statement's `;` read loosely, so a
    /// statement shape the grammar has no rule for is still a tree with the
    /// right words in it instead of one recovery node.
    create_publication_statement: "CREATE" "PUBLICATION" qualified_entity create_tail,
    create_subscription_statement: "CREATE" "SUBSCRIPTION" _entity create_tail,
    create_collation_statement: "CREATE" "COLLATION" ["IF" "NOT" "EXISTS"] qualified_entity create_tail,
    create_conversion_statement: "CREATE" ["DEFAULT"] "CONVERSION" qualified_entity create_tail,
    create_server_statement: "CREATE" "SERVER" ["IF" "NOT" "EXISTS"] _entity create_tail,
    create_database_statement: "CREATE" "DATABASE" _entity create_tail,
    create_user_statement: "CREATE" "USER" _entity create_tail,
    create_role_statement: "CREATE" "ROLE" _entity create_tail,
    create_group_statement: "CREATE" "GROUP" _entity create_tail,
    create_access_method_statement: "CREATE" "ACCESS" _entity _entity create_tail,
    create_rule_statement: "CREATE" [OR_REPLACE] "RULE" _entity create_tail,
    create_event_trigger_statement: "CREATE" "EVENT" "TRIGGER" _entity create_tail,
    create_tablespace_statement: "CREATE" "TABLESPACE" _entity create_tail,
    create_language_statement: "CREATE" [OR_REPLACE] "LANGUAGE" _entity create_tail,
    create_tail_parens: "(" (create_tail_word | ";")* ")",
    create_tail: (create_tail_word)*,
    create_tail_word:
        _entity | NUMBER | STRING | "," | "." | "=" | ARRAY_SUFFIX | COLON2 | create_tail_parens
        | "TRUE" | "FALSE" | "FOREIGN" | "NOTHING" | "RULE" | "NO"
        | "TABLE" | "FUNCTION" | "TRIGGER" | "DOMAIN" | "AGGREGATE"
        | "OPERATOR" | "CAST" | "SET" | "AS"
        | "ON" | "TO" | "BY" | "WITH" | "IN" | "FROM" | "WHERE" | "NOT" | "NULL"
        | "DEFAULT" | "IF" | "EXISTS" | "OR" | "AND" | "VALUES" | "RETURNS" | "UNIQUE"
        | "PRIMARY" | "REFERENCES" | "CHECK" | "CONSTRAINT" | "CASCADE" | "RESTRICT"
        | "EXECUTE" | "USING" | "ASC" | "DESC"
        | "UNION" | "ALL" | "DISTINCT" | "CASE" | "WHEN" | "THEN" | "ELSE" | "END" | "SELECT"
        | "INSERT" | "UPDATE" | "DELETE" | "LIMIT" | "OFFSET" | "ORDER" | "GROUP" | "HAVING"
        | "JOIN" | "LEFT" | "RIGHT" | "FULL" | "INNER" | "OUTER" | "CROSS" | "NATURAL" | "LATERAL"
        | "BEGIN" | "COMMIT" | "ROLLBACK" | "GRANT" | "REVOKE" | "ALTER" | "DROP"
        | "COPY" | "VACUUM" | "ANALYZE" | "REINDEX" | "CLUSTER" | "SAVEPOINT" | "RELEASE"
        | "LISTEN" | "NOTIFY" | "UNLISTEN" | "DO" | "EXPLAIN" | "RESET" | "SHOW" | "PREPARE"
        | "DEALLOCATE" | "DECLARE" | "FETCH" | "MOVE" | "CLOSE" | "MERGE" | "INTO"
        | "RETURNING" | "CONFLICT" | "PARTITION" | "LIKE"
        | "COLLATE" | "AT" | "ZONE" | "INTERVAL" | "SIMILAR" | "VERBOSE"
        | "PROCEDURE",

    call_statement: "CALL" qualified_entity call_arguments,
    lock_statement:
        "LOCK" ["TABLE"] (table_name % ",") ["IN" (_entity | "UPDATE")+] [_entity],
    load_statement: "LOAD" STRING,
    security_label_statement:
        "SECURITY" _entity ["FOR" (_entity | STRING)] "ON" comment_object "IS" (STRING | "NULL"),
    reassign_statement: "REASSIGN" "OWNED" "BY" role_list "TO" role_name,

    // ---- expressions ----

    _expression: precedence _primary {
        or: left "OR" => logical_expression,
        and: left "AND" => logical_expression,
        comparison: left "=" | "!=" | "<>" | "<" | ">" | "<=" | ">=" => comparison,
        generic_operator: left OP => binary_expression,
        qualified_operator: left "OPERATOR" qualified_op_body => binary_expression,
        json_question: left PLACEHOLDER => binary_expression,
        similar_to: left "SIMILAR" "TO" => comparison,
        distinct_from: left "IS" ["NOT"] "DISTINCT" "FROM" => comparison,
        is_null: postfix "IS" ["NOT"] ("NULL" | "TRUE" | "FALSE" | "JSON" ["ARRAY" | IDENT] [("WITH" | "WITHOUT") "UNIQUE" [IDENT]] | IDENT | QUOTED_IDENT) => is_null,
        pattern: left "LIKE" | "ILIKE" => comparison,
        negated_pattern: left "NOT" "LIKE" | "NOT" "ILIKE" => comparison,
        membership: left "IN" => comparison,
        negated_membership: left "NOT" "IN" => comparison,
        between: left "BETWEEN" => between_expression,
        negated_between: left "NOT" "BETWEEN" => between_expression,
        concatenation: left "||" => concatenation,
        addition: left "+" | "-" => arithmetic,
        multiplication: left "*" | "/" | "%" => arithmetic,
        negation: prefix "-" | "+" | "NOT" => unary,
        complement: prefix OP => unary,
        json_access: left "->" | "->>" => member,
        cast: postfix "::" data_type => cast_expression,
        collate: postfix "COLLATE" _entity => collate_expression,
        subscript: postfix subscript_body => member,
        at_time_zone: postfix "AT" "TIME" "ZONE" _at_zone => at_time_zone_expression,
        filter: postfix filter_clause => filter_expression,
        within_group: postfix "WITHIN" "GROUP" within_group_body => within_group_expression,
        window: postfix over_clause => window_expression,
        typed_literal: postfix STRING => typed_literal,
        typed_literal_tz: postfix WITH_TIME_ZONE STRING => typed_literal,
        typed_literal_prec: postfix "PRECISION" STRING => typed_literal,
        typed_literal_var: postfix "VARYING" [type_arguments] STRING => typed_literal,
        call: postfix call_arguments => call,
        member: postfix member_expression => member,
    },

    filter_clause: "FILTER" filter_body,
    filter_body: "(" "WHERE" _expression ")",
    over_clause: "OVER" (window_specification | window_name),
    within_group_body: "(" "ORDER" "BY" (_expression % ",") ")",

    member_expression: "." (_column | "*"),
    qualified_op_body: "(" _entity "." operator_name ")",
    /// One operator word or a run of them: `+`, `@>`, `===` (three `=` tokens).
    operator_name:
        (OP | EQ | LT | GT | PLUS | MINUS | STAR | SLASH | PERCENT | CONCAT | NE | NE2 | LE | GE
            | ARROW | ARROW2)+,
    subscript_body: "[" [_expression] [":" [_expression]] "]",

    _primary:
        literal
        | array_expression
        | _entity
        | paren_expression
        | case_expression
        | cast_expression_call
        | "EXISTS" paren_expression
        | interval_expression
        | any_expression
        | extract_expression,

    literal: NUMBER | STRING | "NULL" | "TRUE" | "FALSE" | "DEFAULT" | PLACEHOLDER,
    /// The operand of `AT TIME ZONE`: a string, an interval, a column.
    _at_zone: _primary,
    array_expression: "ARRAY" array_body,
    array_body: ARRAY_SUFFIX | array_brackets | array_query,
    array_brackets: "[" [_array_element ("," _array_element)*] "]",
    array_query: "(" select_statement ")",
    _array_element: _expression | array_brackets,

    paren_expression:
        "(" (with_statement | select_statement | values_statement | table_statement | _expression ("," _expression)*) ")",
    column_list: "(" (column_ref % ",") ")",
    case_expression: "CASE" [ _expression] (case_when)+ ["ELSE" _expression] "END",
    case_when: "WHEN" _expression "THEN" _expression,
    cast_expression_call: "CAST" cast_body,
    cast_body: "(" _expression "AS" data_type ")",
    interval_expression: "INTERVAL" [type_arguments] (STRING | NUMBER) [_interval_unit],
    _interval_unit: IDENT,
    any_expression: ("ANY" | "SOME" | "ALL") paren_expression,
    extract_expression: "EXTRACT" extract_body,
    extract_body: "(" _interval_unit "FROM" _expression ")",

    call_arguments:
        "("
        [
            with_statement
            | select_statement
            | values_statement
            | "DISTINCT" (_call_item) ("," _call_item)*
            | (_call_item) ("," _call_item)*
        ]
        ")",
    _call_item:
        "*"
        | order_clause
        | "RETURNING" data_type (call_arg_tail)*
        | call_argument,
    /// One call argument: an expression, then the SQL/Postgres tails that ride
    /// on it - JSON key:value pairs, aggregate ORDER BY, the `FROM`/`FOR` of
    /// `substring`/`trim`, named notation `f(mean => 1)` / `f(a := 2)`, and
    /// SQL/JSON & SQL/XML argument clauses (`PASSING`, `AS`, `RETURNING`,
    /// `COLUMNS`, `ON ERROR`/`ON EMPTY`, `WITH/WITHOUT ...`).
    call_argument:
        _expression
        [":" _expression]
        [order_clause]
        ["FROM" _expression ["FOR" _expression]]
        [("=" ">" | COLON_EQ) _expression]
        (call_arg_tail)*,
    call_arg_tail:
        "AS" (_entity (_type_word | type_arguments)* [array_suffixes] | "TRUE" | "FALSE")
        | "RETURNING" data_type
        | "ON"
        | "WITH"
        | "UNIQUE"
        | "NO"
        | "BY"
        | "ORDINALITY"
        | "EXISTS" _entity
        | "ARRAY" _entity
        | ARRAY_SUFFIX
        | WITH_TIME_ZONE
        | _expression,

    _entity: IDENT | QUOTED_IDENT | soft_keyword,
    qualified_entity: _entity ("." _entity)*,
    _column: IDENT | QUOTED_IDENT | soft_keyword,
    /// A keyword that is also a common column name (`type`, `language`,
    /// `key`, ...). It is a keyword only where a statement or a clause starts
    /// with it, and an identifier everywhere a name can stand.
    soft_keyword:
        "TYPE" | "LANGUAGE" | "TEXT" | "TIME" | "COMMENT" | "KEY" | "ROW" | "ROWS" | "RANGE" | "GROUPS"
        | "FIRST" | "LAST" | "ACTION" | "CACHE" | "CYCLE" | "INCREMENT" | "OWNED" | "STORED"
        | "GENERATED" | "ALWAYS" | "IDENTITY" | "SECURITY" | "STRICT" | "STABLE" | "VOLATILE"
        | "IMMUTABLE" | "MATERIALIZED" | "AUTHORIZATION" | "STATISTICS" | "TABLESPACE"
        | "ZEROFILL" | "LOCAL" | "SESSION" | "LOGGED" | "UNLOGGED" | "VARYING" | "PRECISION"
        | "UNSIGNED" | "SIGNED" | "ENUM" | "EXTENSION" | "SEQUENCE" | "SCHEMA" | "VIEW" | "INDEX"
        | "TEMP" | "TEMPORARY"
        | "ROLE" | "ONLY" | "OF" | "FOR" | "WITHOUT"
        | "INHERITS" | "PARALLEL" | "RETURN" | "PUBLICATION" | "SUBSCRIPTION" | "COLLATION" | "WORK"
        | "CONVERSION"
        | "SERVER" | "DATABASE" | "USER" | "EVENT"
        | "CALL" | "LOCK" | "LOAD" | "REASSIGN" | "ACCESS" | "COMPRESSION" | "STORAGE" | "RESTART" | "CONSTRAINTS"
        | "JSON" | "XML",
} }

pub fn lex_sql(c: &mut Cursor) -> Kind {
    use crate::deep::syntax::{COMMENT, UNKNOWN, WHITESPACE};
    let byte = c.peek();
    match byte {
        b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' => {
            c.eat_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'));
            WHITESPACE
        }
        b'-' if c.peek_at(1) == b'-' => {
            lex::line_comment(c);
            COMMENT
        }
        b'/' if c.peek_at(1) == b'*' => {
            lex::block_comment(c, b"/*", b"*/", true);
            COMMENT
        }
        b'\'' => {
            if sql_string(c) {
                STRING
            } else {
                BAD_STRING
            }
        }
        b'"' | b'`' => {
            c.bump();
            c.quoted(byte, true);
            QUOTED_IDENT
        }
        b'[' if c.peek_at(1) == b']' => {
            c.bump_n(2);
            ARRAY_SUFFIX
        }
        // `a[1]`, `a[1:2]`, `arr[i]`: an index follows an operand, so the byte
        // before `[` decides - not the byte after, which is also a letter in
        // the T-SQL `[identifier]` form.
        b'[' if opens_subscript(c) => {
            c.bump();
            LBRACKET
        }
        b'[' => {
            c.bump();
            c.eat_while(|byte| byte != b']' && byte != b'\n');
            c.eat(b']');
            QUOTED_IDENT
        }
        b']' => {
            c.bump();
            RBRACKET
        }
        b'$' if sql_dollar_tag(c) => {
            if sql_dollar_string(c) {
                STRING
            } else {
                BAD_STRING
            }
        }
        b'$' if c.peek_at(1).is_ascii_digit() => {
            c.bump();
            c.eat_while(|byte| byte.is_ascii_digit());
            PLACEHOLDER
        }
        b'?' if matches!(c.peek_at(1), b'|' | b'&') => {
            c.bump_n(2);
            OP
        }
        b'?' => {
            c.bump();
            PLACEHOLDER
        }
        // A psql variable inside a statement: `:'regresslib'`, `:"ident"`, `:dlsuffix`.
        // The interpolation is text substitution, so the quoted forms are a
        // string / quoted identifier and the bare form an identifier (psql
        // substitutes the variable's text wherever a name can appear).
        b':' if c.peek_at(1) == b'\'' => {
            c.bump();
            if sql_string(c) { STRING } else { BAD_STRING }
        }
        b':' if c.peek_at(1) == b'"' => {
            c.bump();
            c.bump();
            c.quoted(b'"', true);
            QUOTED_IDENT
        }
        b':' if c.peek_at(1).is_ascii_alphabetic() || c.peek_at(1) == b'_' => {
            c.bump();
            c.eat_while(lex::is_word_byte);
            IDENT
        }
        b':' if c.peek_at(1) == b':' => {
            c.bump_n(2);
            COLON2
        }
        b':' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            COLON_EQ
        }
        b':' => {
            c.bump();
            COLON
        }
        b'0'..=b'9' => {
            lex::number(c);
            NUMBER
        }
        b'(' => {
            c.bump();
            LPAREN
        }
        b')' => {
            c.bump();
            RPAREN
        }
        b',' => {
            c.bump();
            COMMA
        }
        b';' => {
            c.bump();
            skip_copy_stdin_data(c);
            SEMI
        }
        // `.5`: a number that starts at the dot, as postgres writes it.
        b'.' if c.peek_at(1).is_ascii_digit() => {
            c.bump();
            lex::number(c);
            NUMBER
        }
        b'.' => {
            c.bump();
            DOT
        }
        b'*' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            OP
        }
        b'*' => {
            c.bump();
            STAR
        }
        b'=' => {
            c.bump();
            EQ
        }
        b'!' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            NE
        }
        b'<' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            LE
        }
        b'<' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            NE2
        }
        // Multi-character operators that begin with `<`: `<<`, `<@`, `<->`.
        b'<' if matches!(c.peek_at(1), b'<' | b'@') => {
            c.bump_n(2);
            OP
        }
        b'<' if c.peek_at(1) == b'-' && c.peek_at(2) == b'>' => {
            c.bump_n(3);
            OP
        }
        b'<' => {
            c.bump();
            LT
        }
        b'>' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            GE
        }
        b'>' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            OP
        }
        b'>' => {
            c.bump();
            GT
        }
        b'+' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            OP
        }
        b'+' => {
            c.bump();
            PLUS
        }
        b'-' if c.peek_at(1) == b'>' && c.peek_at(2) == b'>' => {
            c.bump_n(3);
            ARROW2
        }
        b'-' if c.peek_at(1) == b'>' => {
            c.bump_n(2);
            ARROW
        }
        b'-' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            OP
        }
        b'-' => {
            c.bump();
            MINUS
        }
        b'/' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            OP
        }
        b'/' => {
            c.bump();
            SLASH
        }
        b'%' if c.peek_at(1) == b'=' => {
            c.bump_n(2);
            OP
        }
        b'%' => {
            c.bump();
            PERCENT
        }
        b'|' if c.peek_at(1) == b'|' => {
            c.bump_n(2);
            CONCAT
        }
        // The operators the fixed tokens above do not name: `@>`, `&&`, `#>`, `~*`,
        // `^`, `!`, `|`, ... One run of operator bytes is one OP token, so the
        // grammar reads them with a single generic infix row.
        b'|' | b'@' | b'&' | b'~' | b'^' | b'#' => {
            operator_run(c);
            OP
        }
        b'!' => {
            operator_run(c);
            OP
        }
        // A psql meta-command is not SQL: `\set`, `\d`, `\gset`, `\.` ... run to
        // the end of the line and end the statement there, as psql does. They
        // appear both
        // as whole lines and after a statement (`SELECT ... \gset`).
        b'\\' => {
            c.eat_while(|byte| byte != b'\n');
            SEMI
        }
        // Unicode string literals `U&'...'` and unicode quoted identifiers `U&"..."`.
        b'U' | b'u' if c.peek_at(1) == b'&' && c.peek_at(2) == b'\'' => {
            c.bump_n(2);
            if sql_string(c) { STRING } else { BAD_STRING }
        }
        b'U' | b'u' if c.peek_at(1) == b'&' && c.peek_at(2) == b'"' => {
            c.bump_n(2);
            c.bump();
            c.quoted(b'"', true);
            QUOTED_IDENT
        }
        b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
            let start = c.rest();
            let length = c.eat_while(lex::is_word_byte);
            let upper = lex::upper(&start[..length]);
            // `OR REPLACE` is one token: two boolean words in a row are not a
            // construct, and folding them keeps `CREATE OR REPLACE VIEW`
            // distinguishable from `CREATE OR REPLACE FUNCTION` earlier.
            if upper == b"OR" {
                let rest = c.rest();
                let mut index = 0;
                while index < rest.len() && matches!(rest[index], b' ' | b'\t' | b'\r' | b'\n') {
                    index += 1;
                }
                let word = &rest[index..];
                if word.len() >= 7 && word[..7].eq_ignore_ascii_case(b"REPLACE") && !word.get(7).is_some_and(|byte| lex::is_word_byte(*byte)) {
                    c.bump_n(index + 7);
                    return OR_REPLACE;
                }
            }
            // Fold `WITH TIME ZONE` / `WITHOUT TIME ZONE` into one token so
            // typed literals like `timestamp with time zone '...'` do not
            // conflict with trailing `WITH` clauses (`WITH (...)`, `WITH NO DATA`).
            if upper == b"WITH" || upper == b"WITHOUT" {
                let rest = c.rest();
                let mut index = 0;
                while index < rest.len() && matches!(rest[index], b' ' | b'\t' | b'\r' | b'\n') {
                    index += 1;
                }
                let w1 = &rest[index..];
                if w1.len() >= 4 && w1[..4].eq_ignore_ascii_case(b"TIME") && !w1.get(4).is_some_and(|byte| lex::is_word_byte(*byte)) {
                    let mut idx2 = index + 4;
                    while idx2 < rest.len() && matches!(rest[idx2], b' ' | b'\t' | b'\r' | b'\n') {
                        idx2 += 1;
                    }
                    let w2 = &rest[idx2..];
                    if w2.len() >= 4 && w2[..4].eq_ignore_ascii_case(b"ZONE") && !w2.get(4).is_some_and(|byte| lex::is_word_byte(*byte)) {
                        c.bump_n(idx2 + 4);
                        return WITH_TIME_ZONE;
                    }
                }
            }
            keyword(&upper)
        }
        _ => UNKNOWN,
    }
}

/// A `'...'` literal with `''` as the escape for one quote, and a backslash
/// escape where the dialect uses one.
fn sql_string(c: &mut Cursor) -> bool {
    c.bump();
    while !c.at_end() {
        match c.peek() {
            b'\\' => c.bump_n(2),
            b'\'' if c.peek_at(1) == b'\'' => c.bump_n(2),
            b'\'' => {
                c.bump();
                return true;
            }
            _ => c.bump_char(),
        }
    }
    false
}

/// Consume one run of operator bytes for the OP token: `@>`, `!~*`, `&&`,
/// `#>>`, `|/`. The fixed operators (`->`, `||`, `::`, `<=`, ...) are matched
/// before this and keep their own tokens.
/// Whether a `[` at the cursor opens an array subscript (`a[i]`) rather than
/// the T-SQL bracket-identifier form (`[users]`): a subscript follows an
/// operand, so the previous byte is a name character, a closing paren or
/// bracket, or another `[` (a nested array literal).
fn opens_subscript(c: &Cursor) -> bool {
    if c.pos() == 0 {
        return false;
    }
    let prev = c.behind(1);
    prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b')' | b']' | b'[')
}

fn operator_run(c: &mut Cursor) {
    c.eat_while(|byte| {
        matches!(byte, b'@' | b'#' | b'&' | b'~' | b'^' | b'!' | b'|' | b'?' | b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>' | b'=')
    });
}

/// Whether a `$tag$` opener is at the cursor: `$$` or `$name$`.
fn sql_dollar_tag(c: &Cursor) -> bool {
    let rest = c.rest();
    if rest.len() < 2 || rest[0] != b'$' {
        return false;
    }
    let mut index = 1;
    while index < rest.len() && (rest[index].is_ascii_alphanumeric() || rest[index] == b'_') {
        index += 1;
    }
    rest.get(index) == Some(&b'$')
}

/// A `$tag$ ... $tag$` string: the body may hold anything, including `'` and
/// newlines, up to the matching tag.
fn sql_dollar_string(c: &mut Cursor) -> bool {
    let rest = c.rest();
    let mut tag_end = 1;
    while tag_end < rest.len() && rest[tag_end] != b'$' {
        tag_end += 1;
    }
    if tag_end >= rest.len() {
        return false;
    }
    let tag = rest[..=tag_end].to_vec();
    c.bump_n(tag.len());
    while !c.at_end() {
        if c.starts_with(&tag) {
            c.bump_n(tag.len());
            return true;
        }
        c.bump_char();
    }
    false
}

fn keyword(upper: &[u8]) -> Kind {
    match upper {
        b"SELECT" => KW_SELECT, b"DISTINCT" => KW_DISTINCT, b"ALL" => KW_ALL,
        b"FROM" => KW_FROM, b"WHERE" => KW_WHERE, b"GROUP" => KW_GROUP,
        b"BY" => KW_BY, b"HAVING" => KW_HAVING, b"ORDER" => KW_ORDER,
        b"ASC" => KW_ASC, b"DESC" => KW_DESC, b"LIMIT" => KW_LIMIT,
        b"OFFSET" => KW_OFFSET, b"AS" => KW_AS, b"JOIN" => KW_JOIN,
        b"INNER" => KW_INNER, b"LEFT" => KW_LEFT, b"RIGHT" => KW_RIGHT,
        b"FULL" => KW_FULL, b"OUTER" => KW_OUTER, b"CROSS" => KW_CROSS,
        b"NATURAL" => KW_NATURAL, b"LATERAL" => KW_LATERAL,
        b"ON" => KW_ON, b"USING" => KW_USING, b"UNION" => KW_UNION,
        b"INTERSECT" => KW_INTERSECT, b"EXCEPT" => KW_EXCEPT, b"INSERT" => KW_INSERT,
        b"INTO" => KW_INTO, b"VALUES" => KW_VALUES, b"UPDATE" => KW_UPDATE,
        b"SET" => KW_SET, b"DELETE" => KW_DELETE, b"CREATE" => KW_CREATE,
        b"TABLE" => KW_TABLE, b"VIEW" => KW_VIEW, b"INDEX" => KW_INDEX,
        b"ALTER" => KW_ALTER, b"DROP" => KW_DROP, b"ADD" => KW_ADD,
        b"COLUMN" => KW_COLUMN, b"RENAME" => KW_RENAME, b"TO" => KW_TO,
        b"CONCURRENTLY" => KW_CONCURRENTLY,
        b"PRIMARY" => KW_PRIMARY, b"KEY" => KW_KEY, b"FOREIGN" => KW_FOREIGN,
        b"REFERENCES" => KW_REFERENCES, b"UNIQUE" => KW_UNIQUE, b"NOT" => KW_NOT,
        b"NULL" => KW_NULL, b"DEFAULT" => KW_DEFAULT, b"CHECK" => KW_CHECK,
        b"CONSTRAINT" => KW_CONSTRAINT, b"AND" => KW_AND, b"OR" => KW_OR,
        b"IN" => KW_IN, b"IS" => KW_IS, b"LIKE" => KW_LIKE, b"ILIKE" => KW_ILIKE,
        b"BETWEEN" => KW_BETWEEN, b"EXISTS" => KW_EXISTS, b"CASE" => KW_CASE,
        b"WHEN" => KW_WHEN, b"THEN" => KW_THEN, b"ELSE" => KW_ELSE,
        b"END" => KW_END, b"CAST" => KW_CAST, b"INTERVAL" => KW_INTERVAL,
        b"WITH" => KW_WITH, b"RECURSIVE" => KW_RECURSIVE, b"IF" => KW_IF,
        b"CASCADE" => KW_CASCADE, b"RESTRICT" => KW_RESTRICT,
        b"TEXT" => KW_TEXT, b"TIME" => KW_TIME, b"ZONE" => KW_ZONE,
        b"RETURNING" => KW_RETURNING, b"CONFLICT" => KW_CONFLICT, b"DO" => KW_DO,
        b"NOTHING" => KW_NOTHING, b"OVER" => KW_OVER, b"PARTITION" => KW_PARTITION,
        b"WINDOW" => KW_WINDOW, b"FILTER" => KW_FILTER, b"ROWS" => KW_ROWS,
        b"RANGE" => KW_RANGE, b"GROUPS" => KW_GROUPS,
        b"PRECEDING" => KW_PRECEDING, b"FOLLOWING" => KW_FOLLOWING,
        b"UNBOUNDED" => KW_UNBOUNDED, b"CURRENT" => KW_CURRENT, b"ROW" => KW_ROW,
        b"NULLS" => KW_NULLS, b"FIRST" => KW_FIRST, b"LAST" => KW_LAST,
        b"TRUE" => KW_TRUE, b"FALSE" => KW_FALSE, b"ESCAPE" => KW_ESCAPE,
        b"ANY" => KW_ANY, b"SOME" => KW_SOME, b"EXTRACT" => KW_EXTRACT,
        b"ENUM" => KW_ENUM, b"SCHEMA" => KW_SCHEMA, b"SEQUENCE" => KW_SEQUENCE,
        b"EXTENSION" => KW_EXTENSION, b"TYPE" => KW_TYPE,
        b"FUNCTION" => KW_FUNCTION, b"PROCEDURE" => KW_PROCEDURE,
        b"RETURNS" => KW_RETURNS, b"LANGUAGE" => KW_LANGUAGE,
        b"REPLACE" => KW_REPLACE, b"TRUNCATE" => KW_TRUNCATE,
        b"COMMENT" => KW_COMMENT, b"BEGIN" => KW_BEGIN, b"COMMIT" => KW_COMMIT,
        b"ROLLBACK" => KW_ROLLBACK, b"START" => KW_START,
        b"TRANSACTION" => KW_TRANSACTION, b"PRECISION" => KW_PRECISION,
        b"VARYING" => KW_VARYING, b"UNSIGNED" => KW_UNSIGNED,
        b"SIGNED" => KW_SIGNED, b"AUTOINCREMENT" => KW_AUTOINCREMENT,
        b"COLLATE" => KW_COLLATE, b"STORED" => KW_STORED,
        b"GENERATED" => KW_GENERATED, b"ALWAYS" => KW_ALWAYS,
        b"IDENTITY" => KW_IDENTITY, b"NO" => KW_NO, b"DEFINER" => KW_DEFINER,
        b"INVOKER" => KW_INVOKER, b"IMMUTABLE" => KW_IMMUTABLE, b"STABLE" => KW_STABLE,
        b"VOLATILE" => KW_VOLATILE, b"STRICT" => KW_STRICT, b"SECURITY" => KW_SECURITY,
        b"COST" => KW_COST, b"LOGGED" => KW_LOGGED, b"UNLOGGED" => KW_UNLOGGED,
        b"TEMP" => KW_TEMP, b"TEMPORARY" => KW_TEMPORARY, b"SESSION" => KW_SESSION,
        b"LOCAL" => KW_LOCAL, b"OWNED" => KW_OWNED, b"CACHE" => KW_CACHE,
        b"CYCLE" => KW_CYCLE, b"INCREMENT" => KW_INCREMENT, b"ZEROFILL" => KW_ZEROFILL, b"ACTION" => KW_ACTION, b"STATISTICS" => KW_STATISTICS,
        b"TABLESPACE" => KW_TABLESPACE,
        b"AUTHORIZATION" => KW_AUTHORIZATION, b"MATERIALIZED" => KW_MATERIALIZED,
        b"EXPLAIN" => KW_EXPLAIN, b"RESET" => KW_RESET, b"SHOW" => KW_SHOW,
        b"SAVEPOINT" => KW_SAVEPOINT, b"RELEASE" => KW_RELEASE, b"REINDEX" => KW_REINDEX,
        b"VACUUM" => KW_VACUUM, b"ANALYZE" => KW_ANALYZE, b"LISTEN" => KW_LISTEN,
        b"NOTIFY" => KW_NOTIFY, b"UNLISTEN" => KW_UNLISTEN, b"AT" => KW_AT,
        b"SIMILAR" => KW_SIMILAR, b"ARRAY" => KW_ARRAY, b"ROLE" => KW_ROLE,
        b"VERBOSE" => KW_VERBOSE, b"ONLY" => KW_ONLY,
        b"COPY" => KW_COPY, b"GRANT" => KW_GRANT, b"REVOKE" => KW_REVOKE,
        b"DECLARE" => KW_DECLARE, b"CURSOR" => KW_CURSOR, b"FETCH" => KW_FETCH,
        b"MOVE" => KW_MOVE, b"CLOSE" => KW_CLOSE, b"PREPARE" => KW_PREPARE,
        b"EXECUTE" => KW_EXECUTE, b"DEALLOCATE" => KW_DEALLOCATE, b"MERGE" => KW_MERGE,
        b"TRIGGER" => KW_TRIGGER, b"POLICY" => KW_POLICY, b"DOMAIN" => KW_DOMAIN,
        b"AGGREGATE" => KW_AGGREGATE, b"OPERATOR" => KW_OPERATOR,
        b"ORDINALITY" => KW_ORDINALITY, b"ROLLUP" => KW_ROLLUP, b"CUBE" => KW_CUBE,
        b"OVERRIDING" => KW_OVERRIDING, b"OF" => KW_OF, b"FOR" => KW_FOR,
        b"WITHIN" => KW_WITHIN, b"DEFERRABLE" => KW_DEFERRABLE, b"INITIALLY" => KW_INITIALLY,
        b"EXCLUDE" => KW_EXCLUDE, b"CLUSTER" => KW_CLUSTER, b"CHECKPOINT" => KW_CHECKPOINT,
        b"ABORT" => KW_ABORT, b"INHERITS" => KW_INHERITS, b"PARALLEL" => KW_PARALLEL,
        b"RETURN" => KW_RETURN, b"REFRESH" => KW_REFRESH, b"CONVERSION" => KW_CONVERSION,
        b"PUBLICATION" => KW_PUBLICATION,
        b"SUBSCRIPTION" => KW_SUBSCRIPTION, b"COLLATION" => KW_COLLATION,
        b"SERVER" => KW_SERVER, b"DATABASE" => KW_DATABASE, b"USER" => KW_USER,
        b"EVENT" => KW_EVENT, b"RULE" => KW_RULE, b"PREPARED" => KW_PREPARED,
        b"WORK" => KW_WORK, b"WITHOUT" => KW_WITHOUT,
        b"CALL" => KW_CALL, b"LOCK" => KW_LOCK, b"LOAD" => KW_LOAD,
        b"REASSIGN" => KW_REASSIGN, b"ACCESS" => KW_ACCESS,
        b"COMPRESSION" => KW_COMPRESSION, b"STORAGE" => KW_STORAGE,
        b"RESTART" => KW_RESTART, b"CONSTRAINTS" => KW_CONSTRAINTS,
        b"JSON" => KW_JSON, b"XML" => KW_XML,
        _ => IDENT,
    }
}

/// If the `;` just consumed terminates a `COPY ... FROM stdin ...;` statement
/// and the following lines contain inline COPY data ending at `\.`, consume
/// the data block through `\.` so raw data rows are not parsed as SQL.
fn skip_copy_stdin_data(c: &mut Cursor) {
    let pos = c.pos();
    // Require only horizontal whitespace / `--` comment before the newline.
    let rest = c.rest();
    let mut nl = 0usize;
    while nl < rest.len() && matches!(rest[nl], b' ' | b'\t' | b'\r') {
        nl += 1;
    }
    if nl + 1 < rest.len() && rest[nl] == b'-' && rest[nl + 1] == b'-' {
        while nl < rest.len() && rest[nl] != b'\n' {
            nl += 1;
        }
    }
    if nl >= rest.len() || rest[nl] != b'\n' {
        return;
    }
    // Look back over the statement ending at `pos - 1` (bounded to 512 bytes).
    let lookback = (pos - 1).min(512);
    let mut stmt = Vec::with_capacity(lookback);
    for back in (2..=lookback + 1).rev() {
        let b = c.behind(back);
        if b == b';' || (b == b'.' && c.behind(back + 1) == b'\\') {
            stmt.clear();
        } else {
            stmt.push(b.to_ascii_uppercase());
        }
    }
    // Check that the statement contains word `COPY` followed later by `FROM` and `STDIN`.
    let has_word = |hay: &[u8], word: &[u8]| -> Option<usize> {
        let n = word.len();
        if hay.len() < n { return None; }
        for i in 0..=hay.len() - n {
            if &hay[i..i + n] == word
                && (i == 0 || !lex::is_word_byte(hay[i - 1]))
                && (i + n == hay.len() || !lex::is_word_byte(hay[i + n]))
            {
                return Some(i + n);
            }
        }
        None
    };
    // Verify the statement begins with `COPY` (after leading whitespace/comments).
    let mut si = 0usize;
    while si < stmt.len() {
        while si < stmt.len() && matches!(stmt[si], b' ' | b'\t' | b'\r' | b'\n') { si += 1; }
        if si + 1 < stmt.len() && stmt[si] == b'-' && stmt[si + 1] == b'-' {
            while si < stmt.len() && stmt[si] != b'\n' { si += 1; }
            continue;
        }
        break;
    }
    if !(stmt[si..].starts_with(b"COPY")
        && (si + 4 == stmt.len() || !lex::is_word_byte(stmt[si + 4])))
    {
        return;
    }
    let after_copy = si + 4;
    let Some(after_from) = has_word(&stmt[after_copy..], b"FROM") else { return; };
    let tail = &stmt[after_copy + after_from..];
    let mut ti = 0;
    while ti < tail.len() && matches!(tail[ti], b' ' | b'\t' | b'\r' | b'\n') {
        ti += 1;
    }
    if !(tail[ti..].starts_with(b"STDIN")
        && (ti + 5 == tail.len() || !lex::is_word_byte(tail[ti + 5])))
    {
        return;
    }
    // Find a terminator line `\.` at column 0 after the newline.
    let mut i = nl + 1;
    while i < rest.len() {
        if rest[i..].starts_with(b"\\.")
            && (i + 2 == rest.len() || matches!(rest[i + 2], b'\n' | b'\r'))
        {
            let mut end = i + 2;
            if end < rest.len() && rest[end] == b'\r' { end += 1; }
            if end < rest.len() && rest[end] == b'\n' { end += 1; }
            c.bump_n(end);
            return;
        }
        while i < rest.len() && rest[i] != b'\n' {
            i += 1;
        }
        if i < rest.len() {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::deep::tree::{Node, TOKEN};
    use crate::deep::{Budget, Workspace};

    struct Parsed {
        src: Vec<u8>,
        workspace: Workspace,
    }

    impl Parsed {
        fn fixture(name: &str) -> Parsed {
            Self::at("fixtures/longtail/sql", name)
        }

        /// A fixture outside the longtail registry (a corpus-shaped file):
        /// `tests/fixtures.rs` and `tests/longtail.rs` enumerate their own
        /// directories, so a new folder here is read by the test that wants it.
        fn at(folder: &str, name: &str) -> Parsed {
            let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder).join(name);
            let src = std::fs::read(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
            let mut workspace = Workspace::default();
            workspace.parse(&src, &super::SQL, &Budget::default()).unwrap();
            Parsed { src, workspace }
        }

        fn node(&self, index: usize) -> Node {
            self.workspace.tree.nodes[index]
        }

        fn kind(&self, index: usize) -> &'static str {
            super::SQL.name(self.node(index).kind)
        }

        fn is_token(&self, index: usize) -> bool {
            self.node(index).flags & TOKEN != 0
        }

        fn text(&self, index: usize) -> &str {
            let node = self.node(index);
            std::str::from_utf8(&self.src[node.start as usize..node.end as usize]).expect("utf8 fixture")
        }

        fn of_kind(&self, kind: &str) -> Vec<usize> {
            (1..self.workspace.tree.nodes.len())
                .filter(|&index| !self.is_token(index) && self.kind(index) == kind)
                .collect()
        }

        fn leaves_of_kind(&self, kind: &str) -> Vec<usize> {
            (1..self.workspace.tree.nodes.len())
                .filter(|&index| self.is_token(index) && self.kind(index) == kind)
                .collect()
        }

        fn errors(&self) -> usize {
            use crate::deep::syntax::ERROR;
            use crate::deep::tree::HAS_ERROR;
            (0..self.workspace.tree.nodes.len())
                .filter(|&index| self.node(index).kind == ERROR || (self.is_token(index) && self.node(index).flags & HAS_ERROR != 0))
                .count()
        }
    }

    #[test]
    fn a_cte_query_keeps_its_ctes_windows_and_between_nodes() {
        let parsed = Parsed::fixture("sql_cte_window.sql");
        assert_eq!(parsed.errors(), 0, "the fixture must parse cleanly");
        assert_eq!(parsed.of_kind("common_table_expression").len(), 2, "two CTEs, `recent` and `ranked`");
        let windows = parsed.of_kind("window_expression");
        assert_eq!(windows.len(), 3, "RANK, SUM and AVG each carry an OVER clause");
        let first = &parsed.workspace.tree.nodes[windows[0]];
        let text = &parsed.src[first.start as usize..first.end as usize];
        assert!(text.starts_with(b"RANK() OVER (PARTITION BY"), "{:?}", String::from_utf8_lossy(text));
        let between = parsed.of_kind("between_expression");
        assert_eq!(between.len(), 1, "`r.retired BETWEEN 1 AND 3` is one between_expression");
        let span = &parsed.workspace.tree.nodes[between[0]];
        assert_eq!(&parsed.src[span.start as usize..span.end as usize], b"r.retired BETWEEN 1");
    }

    #[test]
    fn a_block_comment_and_a_doubled_quote_literal_are_not_code() {
        let parsed = Parsed::fixture("sql_cte_window.sql");
        let strings: Vec<&str> = parsed.leaves_of_kind("string").iter().map(|&index| parsed.text(index)).collect();
        assert!(strings.contains(&"'it''s quoted'"), "the doubled quote stays inside one string: {strings:?}");
        assert_eq!(parsed.errors(), 0, "the quote inside the block comment is not a string");
    }

    #[test]
    fn on_conflict_and_returning_are_nodes_with_spans() {
        let parsed = Parsed::fixture("sql_upsert.sql");
        assert_eq!(parsed.errors(), 0);
        let clauses = parsed.of_kind("on_conflict_clause");
        assert_eq!(clauses.len(), 1);
        let node = parsed.workspace.tree.nodes[clauses[0]];
        let text = &parsed.src[node.start as usize..node.end as usize];
        assert!(text.starts_with(b"ON CONFLICT (login) DO UPDATE"), "{:?}", String::from_utf8_lossy(text));
        assert!(text.ends_with(b"EXCLUDED.email"), "{:?}", String::from_utf8_lossy(text));
        assert_eq!(parsed.of_kind("returning_clause").len(), 3, "one RETURNING per mutation");
    }

    #[test]
    fn table_constraints_are_nodes() {
        let parsed = Parsed::fixture("sql_constraints.sql");
        assert_eq!(parsed.errors(), 0);
        let constraints = parsed.of_kind("table_constraint");
        assert_eq!(constraints.len(), 4, "three in CREATE TABLE and one added by ALTER TABLE");
        let names: Vec<&str> = constraints.iter().map(|&index| parsed.text(index).split_whitespace().next().unwrap()).collect();
        assert_eq!(names, ["CONSTRAINT", "FOREIGN", "CHECK", "CONSTRAINT"]);
        let actions = parsed.of_kind("referential_action");
        assert_eq!(actions.len(), 3, "two ON DELETE/ON UPDATE clauses plus the named foreign key's");
    }

    #[test]
    fn the_corpus_shapes_parse_cleanly() {
        let parsed = Parsed::at("fixtures/sql", "sql_corpus_shapes.sql");
        assert_eq!(parsed.errors(), 0, "every shape the postgres corpus uses must parse without recovery");
    }

    #[test]
    fn every_prefix_of_the_fixtures_parses_or_errors_without_panicking() {
        for name in ["sql_cte_window.sql", "sql_upsert.sql", "sql_constraints.sql"] {
            let parsed = Parsed::fixture(name);
            for end in (0..parsed.src.len()).step_by(7).chain(std::iter::once(parsed.src.len())) {
                let mut workspace = Workspace::default();
                workspace.parse(&parsed.src[..end], &super::SQL, &Budget::default()).unwrap();
            }
        }
    }
}
