# frozen_string_literal: true

require 'json'
require 'monitor'
require 'time'

module Fulfillment
  DEFAULT_LEASE = 600
  SKU_PATTERN = /\A[A-Z]{3}-\d{4}\z/

  Reservation = Struct.new(:id, :sku, :amount, :expires_at, keyword_init: true) do
    def expired?(now = Time.now)
      expires_at <= now
    end

    def to_h
      super.merge(expires_at: expires_at.utc.iso8601)
    end
  end

  class Conflict < StandardError
    attr_reader :current_revision

    def initialize(current_revision)
      @current_revision = current_revision
      super("Inventory changed at revision #{current_revision}")
    end
  end

  class Inventory
    attr_reader :revision

    def initialize(balances)
      @balances = balances.transform_keys(&:to_s)
      @reservations = {}
      @revision = 0
      @lock = Monitor.new
    end

    def reserve(sku:, amount:, expected_revision: nil, lease: DEFAULT_LEASE)
      raise ArgumentError, 'SKU is invalid' unless SKU_PATTERN.match?(sku)
      raise ArgumentError, 'amount must be positive' unless amount.positive?

      @lock.synchronize do
        if expected_revision && revision != expected_revision
          raise Conflict, revision
        end

        balance = @balances.fetch(sku, 0)
        return nil if balance < amount

        @revision += 1
        reservation = Reservation.new(id: "reservation-#{revision}", sku: sku,
                                      amount: amount, expires_at: Time.now + lease)
        @reservations[reservation.id] = reservation
        @balances[sku] = balance - amount
        reservation
      end
    end

    def release(id)
      @lock.synchronize do
        reservation = @reservations.delete(id)
        return false unless reservation

        @balances[reservation.sku] += reservation.amount
        @revision += 1
        true
      end
    end

    def reap_expired!(now: Time.now)
      @lock.synchronize do
        expired_ids = @reservations.values.select { |reservation| reservation.expired?(now) }.map(&:id)
        expired_ids.count { |id| release(id) }
      end
    end

    def snapshot
      @lock.synchronize do
        { revision: revision, balances: @balances.dup,
          reservations: @reservations.values.map(&:to_h) }
      end
    end
  end

  class RequestHandler
    def initialize(inventory, logger: $stdout)
      @inventory = inventory
      @logger = logger
    end

    def process(raw)
      payload = JSON.parse(raw, symbolize_names: true)
      case payload
      in { action: 'reserve', sku: String => sku, amount: Integer => amount, **rest }
        reservation = @inventory.reserve(sku: sku, amount: amount,
                                         expected_revision: rest[:revision])
        reservation ? success(reservation.to_h) : failure('Insufficient stock', 409)
      in { action: 'release', id: String => id }
        @inventory.release(id) ? success({ released: id }) : failure('Unknown reservation', 404)
      in { action: 'snapshot' }
        success(@inventory.snapshot)
      else
        failure('Unsupported request', 400)
      end
    rescue JSON::ParserError, ArgumentError => error
      failure(error.message, 400)
    rescue Conflict => error
      failure(error.message, 409)
    end

    private

    def success(payload)
      render(200, payload)
    end

    def failure(message, status)
      @logger.puts("[#{status}] #{message}")
      render(status, { error: message })
    end

    def render(status, payload)
      JSON.generate(status: status, data: payload)
    end
  end
end

if $PROGRAM_NAME == __FILE__
  inventory = Fulfillment::Inventory.new('BOX-1001' => 8, 'BAG-1002' => 14)
  handler = Fulfillment::RequestHandler.new(inventory)

  commands = [
    { action: 'reserve', sku: 'BOX-1001', amount: 4 },
    { action: 'reserve', sku: 'BOX-1001', amount: 7 },
    { action: 'snapshot' }
  ]
  commands.each do |command|
    puts handler.process(command.to_json)
  end
end
