%% Forms the grammar covers beyond the basics: records, binaries, specs,
%% types, macro bodies, fun references and maybe blocks.
-module(records).

-export([init/1, handle/2, each/1]).

-include_lib("kernel/include/logger.hrl").

-doc "Record and binary forms.".

-define(MAX(A, B), if A > B -> A; true -> B end).
-define(LOG(Level, Fmt, Args), ?LOG_IMPL(Level, Fmt, Args)).
-define(assertEqual(Expect, Expr),
        begin
            __V = (Expr),
            case __V of
                Expect -> ok;
                __Other -> erlang:error({badmatch, Expect, __Other})
            end
        end).

-record(state, {count = 0 :: non_neg_integer(), name :: atom(), extra = #{}}).
-opaque handle() :: #state{} | undefined.
-type pair(A, B) :: {A, B} | none.
-callback visit(fun((term()) -> ok)) -> ok.
-spec init(#state{}) -> {ok, #state{}} | {error, term()}.

init(#state{count = N} = State) ->
    {ok, State#state{count = N + 1}}.

handle(<<Tag:8, Rest/binary>>, State) ->
    <<A:8/little-signed-integer-unit:8, _/binary>> = Rest,
    case Tag of
        $a -> {ok, State};
        _ when A >= 16#10, A =< 16#FF -> {ok, State};
        _ -> {error, bad}
    end;
handle([H | T], #{key := V} = State) ->
    maybe
        {ok, X} ?= maps:find(H, V),
        {ok, T, X}
    else
        error -> {error, H};
        Other -> Other
    end;
handle(_, State) ->
    F = fun Loop(N) -> case N of 0 -> ok; _ -> Loop(N - 1) end end,
    G = fun self/1,
    H = fun ?MODULE:each/1,
    _ = F(3), _ = G(self), _ = H([1]),
    try
        lists:foreach(fun(X) -> X end, [1, 2]),
        ok
    catch
        C:R:S -> {C, R, S}
    after
        ok
    end,
    receive
        {msg, Msg} -> Msg
    after 100 ->
        timeout
    end,
    State.

each(L) ->
    [X || X <- L, X > 0, is_integer(X)].
