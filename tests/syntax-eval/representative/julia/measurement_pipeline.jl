module MeasurementPipeline

using Dates
using Statistics
using Printf

export Observation, Calibration, summarize, calibrate, read_records

abstract type AbstractMeasurement end

struct Observation{T<:Real} <: AbstractMeasurement
    sensor::String
    when::DateTime
    value::Union{Missing,T}
    quality::Symbol
end

struct Calibration{T<:AbstractFloat}
    offset::T
    gain::T
    lower::T
    upper::T
    function Calibration(offset::T, gain::T, lower::T, upper::T) where {T<:AbstractFloat}
        gain > zero(T) || throw(ArgumentError("gain must be positive"))
        lower <= upper || throw(ArgumentError("invalid calibration interval"))
        new{T}(offset, gain, lower, upper)
    end
end

struct Report
    sensor::String
    total::Int
    accepted::Int
    μ::Union{Missing,Float64}
    σ::Union{Missing,Float64}
end

function calibrate(record::Observation{T}, rule::Calibration) where {T}
    ismissing(record.value) && return Observation{T}(
        record.sensor, record.when, missing, :missing)
    value = rule.offset + record.value * rule.gain
    quality = rule.lower <= value <= rule.upper ? :accepted : :outlier
    Observation{Float64}(record.sensor, record.when, Float64(value), quality)
end

function normalize_key(name::AbstractString)
    key = lowercase(strip(name))
    replace(key, r"\s+" => "_", "-" => "_")
end

function group_records(records::AbstractVector{<:Observation})
    grouped = Dict{String,Vector{Observation}}()
    for record in records
        key = normalize_key(record.sensor)
        push!(get!(() -> Observation[], grouped, key), record)
    end
    grouped
end

function summarize(records::AbstractVector{<:Observation})
    map(sort!(collect(keys(group_records(records))))) do sensor
        group = group_records(records)[sensor]
        samples = Float64[x.value for x in group if x.quality == :accepted && !ismissing(x.value)]
        Report(sensor, length(group), length(samples),
            isempty(samples) ? missing : mean(samples),
            length(samples) > 1 ? std(samples) : missing)
    end
end

function parse_line(line::AbstractString, line_number::Integer)
    parts = split(line, ';'; limit=4)
    length(parts) == 4 || throw(ArgumentError("line $line_number: expected four columns"))
    sensor, timestamp, raw_value, raw_quality = strip.(parts)
    value = isempty(raw_value) ? missing : tryparse(Float64, raw_value)
    value === nothing && throw(ArgumentError("invalid numeric reading: $raw_value"))
    Observation{Float64}(sensor, DateTime(timestamp), value, Symbol(raw_quality))
end

function read_records(path::AbstractString)
    records = Observation{Float64}[]
    open(path, "r") do io
        for (index, line) in enumerate(eachline(io))
            startswith(strip(line), "#") && continue
            try
                push!(records, parse_line(line, index))
            catch err
                @warn "Skipping observation" index exception=(err, catch_backtrace())
            end
        end
    end
    records
end

function Base.show(io::IO, report::Report)
    @printf(io, "%s: %d/%d, mean=%s σ=%s",
        report.sensor, report.accepted, report.total,
        string(report.μ), string(report.σ))
end

function demo()
    timestamp = DateTime(2025, 3, 1, 10)
    values = [17.2, 18.1, 17.9, 17.7]
    observations = [Observation("Capteur 北", timestamp + Minute(i), v, :raw)
                    for (i, v) in enumerate(values)]
    rule = Calibration(0.2, 1.05, 10.0, 30.0)
    calibrated = calibrate.(observations, Ref(rule))
    for report in summarize(calibrated)
        println(report)
    end
end

if abspath(PROGRAM_FILE) == @__FILE__
    demo()
end
end
