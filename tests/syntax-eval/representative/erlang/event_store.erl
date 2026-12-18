-module(event_store).
-behaviour(gen_server).

-export([start_link/1, append/2, events/2, remove_stream/1, stop/0]).
-export([init/1, handle_call/3, handle_cast/2, handle_info/2, terminate/2, code_change/3]).

-define(SERVER, ?MODULE).
-define(MAX_BATCH, 100).

-type stream_id() :: binary().
-type event() :: #{revision := pos_integer(), data := term(), at := integer()}.
-record(state, {streams = #{} :: #{stream_id() => [event()]}, retention = 1000 :: pos_integer()}).

-spec start_link(pos_integer()) -> {ok, pid()} | {error, term()}.
start_link(Retention) when is_integer(Retention), Retention > 0 ->
    gen_server:start_link({local, ?SERVER}, ?MODULE, Retention, []).

-spec append(stream_id(), [term()]) -> {ok, pos_integer()} | {error, term()}.
append(Stream, Batch) -> gen_server:call(?SERVER, {append, Stream, Batch}).

-spec events(stream_id(), non_neg_integer()) -> [event()].
events(Stream, After) -> gen_server:call(?SERVER, {events, Stream, After}).

remove_stream(Stream) -> gen_server:cast(?SERVER, {remove, Stream}).
stop() -> gen_server:stop(?SERVER).

init(Retention) ->
    {ok, #state{retention = Retention}}.

handle_call({append, Stream, Batch}, _From, State)
    when is_binary(Stream), is_list(Batch), length(Batch) > 0, length(Batch) =< ?MAX_BATCH ->
    Existing = maps:get(Stream, State#state.streams, []),
    Revision = case Existing of
        [] -> 0;
        [#{revision := First} | _] -> First
    end,
    At = erlang:system_time(millisecond),
    {NewEvents, LastRevision} = lists:mapfoldl(
        fun(Data, Index) ->
            Next = Index + 1,
            {#{revision => Next, data => Data, at => At}, Next}
        end, Revision, Batch),
    NewestFirst = lists:reverse(NewEvents, Existing),
    Kept = lists:sublist(NewestFirst, State#state.retention),
    Streams = maps:put(Stream, Kept, State#state.streams),
    {reply, {ok, LastRevision}, State#state{streams = Streams}};
handle_call({append, _Stream, _Batch}, _From, State) ->
    {reply, {error, invalid_batch}, State};
handle_call({events, Stream, After}, _From, State) when is_integer(After), After >= 0 ->
    Existing = maps:get(Stream, State#state.streams, []),
    Result = [Event || Event = #{revision := Revision} <- Existing, Revision > After],
    {reply, lists:reverse(Result), State};
handle_call(_Request, _From, State) ->
    {reply, {error, unknown_request}, State}.

handle_cast({remove, Stream}, State) ->
    {noreply, State#state{streams = maps:remove(Stream, State#state.streams)}};
handle_cast(_Message, State) -> {noreply, State}.

handle_info({'DOWN', _Ref, process, _Pid, _Reason}, State) -> {noreply, State};
handle_info(_Unexpected, State) -> {noreply, State}.

terminate(_Reason, #state{streams = Streams}) ->
    io:format("closing event store with ~p streams~n", [map_size(Streams)]), ok.

code_change(_OldVersion, State, _Extra) -> {ok, State}.

-ifdef(TEST).
-include_lib("eunit/include/eunit.hrl").

append_and_read_test_() ->
    {setup, fun() -> {ok, _} = start_link(5) end,
     fun(_) -> stop() end,
     fun(_) ->
         [?_assertEqual({ok, 2}, append(<<"dock">>, [{received, 3}, {released, 1}])),
          ?_assertMatch([#{revision := 2, data := {released, 1}}], events(<<"dock">>, 1)),
          ?_assertEqual([], events(<<"absent">>, 0)),
          ?_assertEqual({error, invalid_batch}, append(<<"dock">>, []))]
     end}.
-endif.
