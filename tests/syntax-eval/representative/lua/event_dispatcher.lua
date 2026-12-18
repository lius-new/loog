local Dispatcher = {}
Dispatcher.__index = Dispatcher

local function sort_listeners(list)
    table.sort(list, function(a, b)
        if a.priority == b.priority then
            return a.sequence < b.sequence
        end
        return a.priority > b.priority
    end)
end

function Dispatcher.new(options)
    options = options or {}
    return setmetatable({
        topics = {},
        sequence = 0,
        queued = {},
        error_handler = options.error_handler or function(message)
            io.stderr:write(message, "\n")
        end
    }, Dispatcher)
end

function Dispatcher:subscribe(topic, handler, options)
    assert(type(topic) == "string" and #topic > 0, "topic required")
    assert(type(handler) == "function", "handler required")
    options = options or {}
    self.sequence = self.sequence + 1
    local listener = {
        handler = handler,
        priority = options.priority or 0,
        once = options.once == true,
        sequence = self.sequence,
        active = true,
    }

    local listeners = self.topics[topic] or {}
    listeners[#listeners + 1] = listener
    self.topics[topic] = listeners
    sort_listeners(listeners)

    return function()
        if not listener.active then return false end
        listener.active = false
        return true
    end
end

function Dispatcher:emit(topic, ...)
    local listeners = self.topics[topic] or {}
    local delivered, failures = 0, {}
    local snapshot = {}
    for index, listener in ipairs(listeners) do
        snapshot[index] = listener
    end

    for _, listener in ipairs(snapshot) do
        if listener.active then
            local ok, result = pcall(listener.handler, ...)
            if ok then
                delivered = delivered + 1
                if listener.once then listener.active = false end
            else
                failures[#failures + 1] = result
                self.error_handler(("topic %q: %s"):format(topic, tostring(result)))
            end
        end
    end

    local active = {}
    for _, listener in ipairs(self.topics[topic] or {}) do
        if listener.active then active[#active + 1] = listener end
    end
    self.topics[topic] = active
    return delivered, failures
end

function Dispatcher:enqueue(topic, ...)
    self.queued[#self.queued + 1] = { topic = topic, args = table.pack(...) }
end

function Dispatcher:run()
    return coroutine.wrap(function()
        while #self.queued > 0 do
            local job = table.remove(self.queued, 1)
            local count, failures = self:emit(job.topic, table.unpack(job.args, 1, job.args.n))
            coroutine.yield(job.topic, count, failures)
        end
    end)
end

function Dispatcher:stats()
    local result = {}
    for topic, listeners in pairs(self.topics) do
        result[topic] = #listeners
    end
    return result
end

local function demo()
    local bus = Dispatcher.new()
    local subscription = bus:subscribe("sensor.updated", function(event)
        local id = event.id:match("^([^:]+):%d+$")
        print("Sensor", id, event.temperature)
    end, { priority = 20 })

    bus:subscribe("sensor.updated", function(event)
        print([[Reporting payload
Recorded at the local demonstration station.]], event.time)
    end, { once = true })

    bus:enqueue("sensor.updated", { id = "café:01", temperature = 17.5, time = os.time() })
    bus:enqueue("sensor.updated", { id = "北:02", temperature = 18.1, time = os.time() })
    for topic, delivered in bus:run() do
        print("Delivered", topic, delivered)
    end
    subscription()
end

return { Dispatcher = Dispatcher, demo = demo }
