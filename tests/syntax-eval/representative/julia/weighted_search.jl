module WeightedSearch

export Edge, Graph, shortest_path

struct Edge{K,W<:Real}
    destination::K
    weight::W
end

struct Graph{K,W<:Real}
    outgoing::Dict{K,Vector{Edge{K,W}}}
end

Graph{K,W}() where {K,W<:Real} = Graph(Dict{K,Vector{Edge{K,W}}}())

function add_vertex!(graph::Graph{K,W}, key::K) where {K,W}
    get!(() -> Edge{K,W}[], graph.outgoing, key)
    graph
end

function connect!(graph::Graph{K,W}, origin::K, destination::K, cost::W) where {K,W}
    cost >= zero(W) || throw(DomainError(cost, "negative edge weight"))
    add_vertex!(graph, origin)
    add_vertex!(graph, destination)
    push!(graph.outgoing[origin], Edge(destination, cost))
    return graph
end

function shortest_path(graph::Graph{K,W}, start::K, goal::K) where {K,W}
    haskey(graph.outgoing, start) || throw(KeyError(start))
    distances = Dict{K,W}(start => zero(W))
    predecessors = Dict{K,K}()
    visited = Set{K}()
    while true
        candidates = (k => v for (k,v) in distances if !(k in visited))
        best = reduce((a,b) -> a === nothing || b.second < a.second ? b : a, candidates; init=nothing)
        best === nothing && return nothing
        node, distance = best
        node == goal && break
        push!(visited, node)
        for edge in graph.outgoing[node]
            candidate = distance + edge.weight
            if !haskey(distances, edge.destination) || candidate < distances[edge.destination]
                distances[edge.destination] = candidate
                predecessors[edge.destination] = node
            end
        end
    end
    path = K[goal]
    while last(path) != start
        push!(path, predecessors[last(path)])
    end
    (nodes = reverse(path), total = distances[goal])
end

function complete_example()
    graph = Graph{String, Float64}()
    connect!(graph, "入口", "north", 1.5)
    connect!(graph, "入口", "west", 4.0)
    connect!(graph, "north", "west", 1.1)
    connect!(graph, "north", "exit", 4.8)
    connect!(graph, "west", "exit", 1.2)
    result = shortest_path(graph, "入口", "exit")
    @assert result !== nothing
    println(join(result.nodes, " → "), " weight = ", result.total)
end

if abspath(PROGRAM_FILE) == @__FILE__
    complete_example()
end
end
