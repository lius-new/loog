-module(batch_reader).
-export([read/1, group/1, render/1, demo/0]).

-define(MAX_LINE, 4096).
-record(sample, {station :: binary(), value :: number(), tag = <<>> :: binary()}).
-type parse_result() :: {ok, #sample{}} | {error, atom()}.

-spec parse(binary()) -> parse_result().
parse(Line) when byte_size(Line) > ?MAX_LINE -> {error, too_long};
parse(Line) ->
    case binary:split(Line, <<";">>, [global]) of
        [Station, Value0, Tag] when Station =/= <<>> ->
            try binary_to_float(Value0) of
                Value -> {ok, #sample{station = Station, value = Value, tag = Tag}}
            catch error:badarg ->
                try binary_to_integer(Value0) of
                    IntegerValue -> {ok, #sample{station = Station, value = IntegerValue, tag = Tag}}
                catch error:badarg -> {error, invalid_number}
                end
            end;
        _ -> {error, invalid_columns}
    end.

-spec read(binary()) -> {[#sample{}], [{binary(), atom()}]}.
read(Source) ->
    Lines = binary:split(Source, <<"\n">>, [global, trim_all]),
    {Good, Bad} = lists:foldl(fun
        (Line, {Samples, Errors}) ->
            case parse(Line) of
                {ok, Sample} -> {[Sample | Samples], Errors};
                {error, Why} -> {Samples, [{Line, Why} | Errors]}
            end
    end, {[], []}, Lines),
    {lists:reverse(Good), lists:reverse(Bad)}.

-spec group([#sample{}]) -> #{binary() => map()}.
group(Samples) ->
    Sums = lists:foldl(fun(#sample{station = Station, value = V, tag = Tag}, Acc) ->
        Initial = #{count => 1, sum => V, tags => [Tag]},
        maps:update_with(Station, fun(#{count := N, sum := Total, tags := Tags} = Stats) ->
            Stats#{count := N + 1, sum := Total + V, tags := lists:usort([Tag | Tags])}
        end, Initial, Acc)
    end, #{}, Samples),
    maps:map(fun(_, #{count := N, sum := Total} = Stats) ->
        Stats#{mean => Total / N}
    end, Sums).

render(Groups) ->
    [io_lib:format("~ts: ~.2f (~p entries)~n", [Station, Mean, Count]) ||
        {Station, #{mean := Mean, count := Count}} <- lists:sort(maps:to_list(Groups))].

demo() ->
    Data = <<"dock;8.5;ready\nnorth;23.1;ok\ndock;9.5;busy\ninvalid line\n">>,
    {Samples, Rejected} = read(Data),
    io:put_chars(render(group(Samples))),
    #{sample_count => length(Samples), rejected => Rejected}.
