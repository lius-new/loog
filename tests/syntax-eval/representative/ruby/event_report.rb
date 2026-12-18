# frozen_string_literal: true

require 'csv'
require 'time'

module Analytics
  Event = Struct.new(:category, :region, :count, :timestamp, keyword_init: true)

  class Report
    include Enumerable

    def initialize(events)
      @events = events.freeze
    end

    def each(&block)
      return enum_for(:each) unless block_given?

      @events.each(&block)
    end

    def grouped_by_region
      group_by(&:region).transform_values { |events| self.class.new(events) }
    end

    def totals
      each_with_object(Hash.new(0)) do |event, totals|
        totals[event.category] += event.count
      end
    end

    def latest
      max_by(&:timestamp)
    end

    def self.read(source)
      events = CSV.parse(source, headers: true).map.with_index do |row, index|
        Event.new(category: row.fetch('category'), region: row.fetch('region'),
                  count: Integer(row.fetch('count')), timestamp: Time.iso8601(row.fetch('timestamp')))
      rescue ArgumentError => error
        warn "Skipping line #{index + 2}: #{error.message}"
        nil
      end
      new(events.compact)
    end

    def to_markdown
      header = <<~MARKDOWN
        | Region | Latest event | Category totals |
        | :----- | :----------- | --------------: |
      MARKDOWN
      body = grouped_by_region.sort.map do |region, report|
        timestamp = report.latest&.timestamp&.utc&.iso8601 || '—'
        summary = report.totals.map { |key, value| "#{key}: #{value}" }.join(', ')
        "| #{region} | #{timestamp} | #{summary} |"
      end
      header + body.join("\n") + "\n"
    end
  end
end

data = <<~CSV
  category,region,count,timestamp
  delivered,北仓,10,2025-02-01T10:00:00Z
  delayed,北仓,1,2025-02-01T10:15:00Z
  delivered,South,15,2025-02-01T10:30:00Z
  returned,South,2,2025-02-02T10:00:00Z
CSV

puts Analytics::Report.read(data).to_markdown if $PROGRAM_NAME == __FILE__
