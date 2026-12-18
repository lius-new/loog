local Loader = {}
Loader.__index = Loader

local function get_extension(path)
    return path:match("%.([%w_]+)$") or ""
end

function Loader.create(options)
    options = options or {}
    return setmetatable({
        handlers = {},
        cache = setmetatable({}, { __mode = "v" }),
        resolve = options.resolve or function(path) return path end,
    }, Loader)
end

setmetatable(Loader, {
    __call = function(_, options)
        return Loader.create(options)
    end
})

function Loader:register(extension, handler)
    assert(extension and type(handler) == "function", "invalid handler")
    self.handlers[extension:lower()] = handler
    return self
end

function Loader:load(path, ...)
    local resolved = self.resolve(path)
    if self.cache[resolved] then return self.cache[resolved] end
    local extension = get_extension(resolved):lower()
    local handler = self.handlers[extension]
    if not handler then
        return nil, ("Unknown extension %q for %q"):format(extension, path)
    end
    local ok, value = pcall(handler, resolved, ...)
    if not ok then return nil, value end
    self.cache[resolved] = value
    return value
end

function Loader:load_all(paths)
    local results = {}
    for _, path in ipairs(paths) do
        local value, error_message = self:load(path)
        results[#results + 1] = { path = path, value = value, error = error_message }
    end
    return results
end

function Loader:stream(paths)
    return coroutine.wrap(function()
        for _, path in ipairs(paths) do
            local value, error_message = self:load(path)
            coroutine.yield(path, value, error_message)
        end
    end)
end

local function line_handler(path)
    local file = assert(io.open(path, "r"))
    local records = {}
    for line in file:lines() do
        local name, value = line:match("^%s*([%w_-]+)%s*=%s*(.-)%s*$")
        if name then records[name] = tonumber(value) or value end
    end
    file:close()
    return records
end

--[[
    This module is loaded by a small demonstration client.
    Handlers can be registered before resources are requested.
]]
local loader = Loader({ resolve = function(path) return path:gsub("\\", "/") end })
loader:register("cfg", line_handler):register("ini", line_handler)

return { Loader = Loader, default = loader }
