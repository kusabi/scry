-- The part of the original's Lua that is easier to say in Lua. `native` holds what Rust gives us.
local native = ...
local timers = {}

-- Lua's own, but none of them can keep the processor busy where a limit on instructions does not count: that is in
-- C and while a table is thrown away. What a script changes in `string` and `table` later on does not reach us.
local pcall_, xpcall_, resume_ = pcall, xpcall, coroutine.resume
local setmetatable_, sort_, concat_, rep_ = setmetatable, table.sort, table.concat, string.rep
local rawget, type, select, tostring, tonumber, error = rawget, type, select, tostring, tonumber, error
local sub, byte, unpack, find_ = string.sub, string.byte, table.unpack, native.find
local seek, on_time, is_late = native.seek, native.on_time, native.is_late
string.dump = nil

-- Whoever catches the error of a script that took too long does not get to go on.
local function in_time(...)
  on_time()
  return ...
end
-- The original's errors are text, and scripts compare them to say each only once. Ours from Rust are new objects.
-- Where in the code it was is not part of them.
local plain_find = string.find
local function text_of(problem)
  if type(problem) ~= "userdata" then return problem end
  local text = tostring(problem)
  local stack = plain_find(text, "\nstack traceback:", 1, true)
  return stack and sub(text, 1, stack - 1) or text
end
local function as_text(ok, problem, ...)
  if not ok then problem = text_of(problem) end
  return ok, problem, ...
end
function pcall(...) return in_time(as_text(pcall_(...))) end
function xpcall(f, handler, ...)
  -- Nor does what looks at the error: that may fail in turn, again and again.
  local function look(problem)
    if is_late() then return problem end
    return handler(text_of(problem))
  end
  return in_time(xpcall_(f, look, ...))
end
local safe = pcall

-- One that was started earlier goes on in the middle of a function, which nobody sees being called.
local born, create_ = setmetatable_({}, { __mode = "k" }), coroutine.create
function coroutine.create(f)
  local co = create_(f)
  born[co] = native.run()
  return co
end
local function resume(co, ...)
  if type(co) == "thread" and native.is_foreign(born[co]) then
    error("a coroutine that was started before cannot go on in a cheat that writes", 3)
  end
  return in_time(resume_(co, ...))
end
function coroutine.resume(co, ...) return resume(co, ...) end
local create = coroutine.create
local function pass(ok, ...)
  if ok then return ... end
  error((...), 0)
end
function coroutine.wrap(f)
  local co = create(f)
  return function(...) return pass(resume(co, ...)) end
end

function setmetatable(t, meta)
  if type(meta) == "table" and rawget(meta, "__gc") ~= nil then error("__gc is not available here", 2) end
  return setmetatable_(t, meta)
end

function table.sort(t, less)
  if native.has_own_length(t) then error("a table with __len cannot be sorted here", 2) end
  return sort_(t, less)
end

function table.concat(t, between, from, to)
  from, to = from or 1, to or #t
  if to > from and (to - from < 0 or to - from > 1 << 26) then error("too much to concatenate", 2) end
  return concat_(t, between, from, to)
end

function table.insert(t, ...)
  local count, last = select("#", ...), #t + 1
  if count == 1 then
    t[last] = (...)
    return
  end
  local at, value = ...
  if count ~= 2 then error("wrong number of arguments to 'insert'", 2) end
  if math.type(at) ~= "integer" or at < 1 or at > last then
    error("bad argument #2 to 'insert' (position out of bounds)", 2)
  end
  for i = last, at + 1, -1 do t[i] = t[i - 1] end
  t[at] = value
end

function table.remove(t, at)
  local count = #t
  at = at or count
  if at ~= count and (math.type(at) ~= "integer" or at < 1 or at > count + 1) then
    error("bad argument #1 to 'remove' (position out of bounds)", 2)
  end
  local value = t[at]
  for i = at, count - 1 do t[i] = t[i + 1] end
  t[at < count and count or at] = nil
  return value
end

function table.move(from, first, last, at, to)
  to = to or from
  if last >= first then
    if at > last or at <= first or to ~= from then
      for i = 0, last - first do to[at + i] = from[first + i] end
    else
      for i = last - first, 0, -1 do to[at + i] = from[first + i] end
    end
  end
  return to
end

function string.rep(s, count, between)
  if s == "" and (between == nil or between == "") then return "" end
  return rep_(s, count, between)
end

-- Text patterns, see `lua_pattern.rs`.
function string.find(s, pattern, from, plain) return find_(s, pattern, from, plain and true or false, true) end
function string.match(s, pattern, from) return find_(s, pattern, from, false, false) end

function string.gmatch(s, pattern)
  s, pattern = sub(s, 1), sub(pattern, 1)
  local at, last = 1, nil
  local function give(start, stop, ...)
    if not start then at = #s + 2 return nil end
    at, last = stop, stop
    return ...
  end
  return function()
    if at > #s + 1 then return nil end
    return give(seek(s, pattern, at, last, false))
  end
end

-- The text to put in, cut at its captures: those are numbers.
local function pieces(text)
  local out, from, at = {}, 1, 1
  while at <= #text do
    if byte(text, at) == 37 then
      local next = sub(text, at + 1, at + 1)
      local digit = byte(next)
      if from < at then out[#out + 1] = sub(text, from, at - 1) end
      if next == "%" then out[#out + 1] = "%"
      elseif digit and digit >= 48 and digit <= 57 then out[#out + 1] = digit - 48
      else error("invalid use of '%' in replacement string", 3) end
      at = at + 2
      from = at
    else
      at = at + 1
    end
  end
  if from <= #text then out[#out + 1] = sub(text, from) end
  return out
end

function string.gsub(s, pattern, new, most)
  s, pattern, most = sub(s, 1), sub(pattern, 1), most or #s + 1
  local kind = type(new)
  local parts
  if kind == "string" or kind == "number" then parts = pieces(tostring(new))
  elseif kind ~= "table" and kind ~= "function" then
    error("bad argument #3 to 'gsub' (string/function/table expected, got " .. kind .. ")", 2)
  end
  local only_here = sub(pattern, 1, 1) == "^"
  if only_here then pattern = sub(pattern, 2) end
  local out, count, at, last = {}, 0, 1, nil
  local function put(start, stop, ...)
    if not start then return false end
    local whole = sub(s, start, stop - 1)
    out[#out + 1] = sub(s, at, start - 1)
    if parts then
      for i = 1, #parts do
        local part = parts[i]
        if part == 0 then part = whole
        elseif type(part) == "number" then
          if part > select("#", ...) then error("invalid capture index %" .. part .. " in replacement string", 3) end
          part = tostring((select(part, ...)))
        end
        out[#out + 1] = part
      end
    else
      local value
      if kind == "table" then value = new[(...)] else value = new(...) end
      if not value then value = whole
      elseif type(value) ~= "string" and type(value) ~= "number" then
        error("invalid replacement value (a " .. type(value) .. ")", 3)
      end
      out[#out + 1] = value
    end
    at, last, count = stop, stop, count + 1
    return true
  end
  while count < most and put(seek(s, pattern, at, last, only_here)) do
    if only_here then break end
  end
  out[#out + 1] = sub(s, at)
  return concat_(out), count
end

-- What the original has and we do not says so, also to a script that catches the error.
local missing = {}
for name in string.gmatch(native.not_yet, "%S+") do
  if _G[name] == nil then
    missing[name] = function() native.deny(name) end
    _G[name] = missing[name]
  end
end
for _, name in ipairs { "io", "os", "debug" } do
  missing[name] = setmetatable_({}, {
    __index = function(_, part) native.deny(name .. "." .. tostring(part)) end,
  })
  _G[name] = missing[name]
end
-- Those of cheats are in `lua/timers.rs`: `createTimer(owner, enabled)`, or `createTimer(time, f, ...)` to run once.
function createTimer(owner, enabled, ...)
  if native.is_in_block() then
    if type(owner) ~= "number" then return native.timer(enabled ~= false) end
    local run, values = enabled, table.pack(...)
    if type(run) ~= "function" then error("createTimer: a function is needed", 2) end
    return native.timer(true, math.floor(owner), function() run(unpack(values, 1, values.n)) end)
  end
  local timer = { Interval = 1000, Enabled = enabled ~= false, due = 0 }
  function timer.destroy() timers[timer] = nil end
  timers[timer] = true
  return timer
end

-- Places in the game with these bytes: a pattern, or numbers one by one.
local function pattern_of(first, ...)
  if type(first) ~= "number" then return first, ... end
  local bytes = { first, ... }
  for i, byte in ipairs(bytes) do bytes[i] = string.format("%02X", byte & 255) end
  return concat_(bytes, " ")
end
function AOBScan(...)
  native.only_in_block("AOBScan")
  local pattern, flags, align, by = pattern_of(...)
  local found = native.scan(nil, pattern, flags, align, by, true)
  if not found then return nil end
  local list = { Count = #found }
  local strings = {}
  for i, at in ipairs(found) do
    strings[i - 1] = string.format("%08X", at)
    list[i - 1] = strings[i - 1]
  end
  list.String, list.Strings = strings, strings
  function list.getCount() return list.Count end
  -- Called with a dot or a colon, as tables do both.
  function list.getString(a, b) return strings[b or a] end
  function list.destroy() end
  list.Destroy, list.free = list.destroy, list.destroy
  return list
end
function AOBScanUnique(...)
  native.only_in_block("AOBScanUnique")
  local pattern, flags, align, by = pattern_of(...)
  local found = native.scan(nil, pattern, flags, align, by, false)
  return found and found[1]
end
function AOBScanModuleUnique(module, ...)
  native.only_in_block("AOBScanModuleUnique")
  local pattern, flags, align, by = pattern_of(...)
  local found = native.scan(module, pattern, flags, align, by, false)
  return found and found[1]
end

-- A stand-in for the original's window: what is changed is kept and does nothing.
local form_values = { Caption = "", Visible = true, Left = 0, Top = 0, Width = 800, Height = 600 }
local form_does = {}
for name in string.gmatch("show hide bringToFront minimize maximize restore repaint update refresh centerScreen", "%S+") do
  form_does[name] = function() end
end
for name in pairs(form_values) do
  form_does["get" .. name] = function() return form_values[name] end
  form_does["set" .. name] = function(a, b) if b == nil then b = a end form_values[name] = b end
end
-- Menus: what a script puts there is kept, and nothing is shown or clicked.
local function menu_item()
  local item = { Caption = "", Name = "", Visible = true, Enabled = true, Count = 0 }
  -- Called with a dot or a colon, as tables do both.
  function item.add(a, b)
    item[item.Count] = b or a
    item.Count = item.Count + 1
  end
  function item.destroy() end
  return item
end
function createMenuItem() return menu_item() end
form_does.Menu = { Items = menu_item() }
-- Parts of the window that tables hide to make it smaller.
for name in string.gmatch("Splitter1 Panel4 Panel5", "%S+") do form_does[name] = { Visible = true } end
-- Tables look for these, and do without.
local not_there = { Edit3 = true }
local main_form = setmetatable_({}, {
  __index = function(_, key)
    local value = form_values[key]
    if value == nil then value = form_does[key] end
    if value == nil and not not_there[key] then native.deny("getMainForm()." .. tostring(key)) end
    return value
  end,
  __newindex = function(_, key, value) form_values[key] = value end,
})
function getMainForm() return main_form end

-- Boxes, see `lua/boxes.rs`. They give what the original's do.
mtWarning, mtError, mtInformation, mtConfirmation, mtCustom = 0, 1, 2, 3, 4
mbYes, mbNo, mbOK, mbCancel, mbAbort, mbRetry, mbIgnore, mbAll, mbNoToAll, mbYesToAll, mbHelp, mbClose =
  0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
mrNone, mrOk, mrCancel, mrAbort, mrRetry, mrIgnore, mrYes, mrNo, mrAll, mrNoToAll, mrYesToAll, mrClose =
  0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
mrOK = mrOk
function showMessage(text)
  native.only_in_block("showMessage")
  native.box(tostring(text))
end
-- `messageDialog(text, type, buttons...)`, or with a title first.
function messageDialog(...)
  native.only_in_block("messageDialog")
  local args = table.pack(...)
  local first = type(args[2]) == "string" and 2 or 1
  local buttons = {}
  for i = first + 2, args.n do buttons[#buttons + 1] = args[i] end
  local caption = first == 2 and tostring(args[1]) or nil
  return (native.box(tostring(args[first]), caption, args[first + 1], nil, buttons))
end
function inputQuery(caption, prompt, initial)
  native.only_in_block("inputQuery")
  local result, typed =
    native.box(tostring(prompt or ""), tostring(caption or ""), nil, tostring(initial or ""), { mbOK, mbCancel })
  if result == mrOk then return typed end
  return nil
end
function sleep(time)
  native.only_in_block("sleep")
  return native.sleep(time)
end
-- There is one thread here, so nothing else can be busy.
function synchronize(run, ...)
  if type(run) == "string" then run = _G[run] end
  if type(run) ~= "function" then error("synchronize: a function is needed", 2) end
  return (run(...))
end

function createMemoryStream()
  local stream, data = { Size = 0, Position = 0 }, ""
  function stream.fill(text) data, stream.Size, stream.Position = text, #text, 0 end
  function stream.read(count)
    local from = stream.Position
    stream.Position = math.min(from + count, #data)
    return native.bytes(data:sub(from + 1, from + count))
  end
  function stream.destroy() data = "" end
  return stream
end

function saveTable(target)
  native.not_in_block("saveTable")
  if type(target) ~= "table" or not target.fill then error("a table script cannot write files", 2) end
  target.fill(native.xml())
end

-- To look at only: a script that wants to change the table should say so instead of failing silently.
local function record(values)
  return setmetatable({}, {
    __index = values,
    __newindex = function(_, name, value)
      if values[name] ~= value then error("a table script cannot change " .. tostring(name) .. " yet", 2) end
    end,
  })
end

-- The entries themselves are in `lua/records.rs`.
local list = native.list
function getAddressList() return list end
AddressList = list
function memoryrecord_freeze(entry) entry.Active = true end
function memoryrecord_unfreeze(entry) entry.Active = false end

-- Types that the table makes up: how to show some bytes. `customs` is what Rust asks for a value.
local customs = {}
function registerCustomTypeLua(name, size, show)
  native.not_in_block("registerCustomTypeLua")
  if type(name) ~= "string" or type(show) ~= "function" then error("registerCustomTypeLua: a name, size and function are needed", 2) end
  if math.type(size) ~= "integer" or size < 1 or size > 200 then error("registerCustomTypeLua: this size is not possible", 2) end
  customs[name] = { name = name, size = size, show = show }
  return getCustomType(name)
end
function getCustomType(name)
  local custom = customs[name]
  return custom and record { name = custom.name, Name = custom.name, bytesize = custom.size, ByteSize = custom.size }
end

-- Structures as the table has them. Fields keep the name of their type here, which the original loses on loading.
vtByte, vtWord, vtDword, vtQword, vtSingle, vtDouble, vtString, vtUnicodeString = 0, 1, 2, 3, 4, 5, 6, 7
vtByteArray, vtBinary, vtAll, vtAutoAssembler, vtPointer, vtCustom, vtGrouped = 8, 9, 10, 11, 12, 13, 14
local kinds = {
  ["Byte"] = vtByte, ["2 Bytes"] = vtWord, ["4 Bytes"] = vtDword, ["8 Bytes"] = vtQword, ["Float"] = vtSingle,
  ["Double"] = vtDouble, ["String"] = vtString, ["Unicode String"] = vtUnicodeString, ["Array of byte"] = vtByteArray,
  ["Binary"] = vtBinary, ["Pointer"] = vtPointer, ["Custom"] = vtCustom,
}
function getStructureCount()
  native.not_in_block("getStructureCount")
  return native.structure_count()
end
function getStructure(index)
  native.not_in_block("getStructure")
  local name, fields = native.structure(index)
  if not name then return nil end
  local elements = {}
  for i, f in ipairs(fields) do
    elements[i - 1] = record {
      Offset = f.offset, Name = f.name, Vartype = kinds[f.type], CustomTypeName = f.custom, Bytesize = f.size,
    }
  end
  local s = { Name = name, Count = #fields, Element = elements }
  function s.getElement(i) return elements[i] end
  return record(s)
end

function print(...)
  local parts = table.pack(...)
  for i = 1, parts.n do parts[i] = tostring(parts[i]) end
  native.say(concat_(parts, "\t"))
end

-- Runs the timers whose time has come. `all`: the game is another one, so do not wait.
local function tick(now, all)
  local due = {}
  for timer in pairs(timers) do
    if timer.Enabled and type(timer.OnTimer) == "function" and (all or now >= timer.due) then due[#due + 1] = timer end
  end
  for _, timer in ipairs(due) do
    if timers[timer] then
      timer.due = now + timer.Interval
      local ok, problem = safe(timer.OnTimer, timer)
      if not ok and timer.problem ~= problem then
        timer.problem = problem
        native.say(tostring(problem))
      end
    end
  end
end

-- For the table's own script only.
for _, name in ipairs {
  "saveTable", "registerCustomTypeLua", "getStructureCount", "getStructure",
} do
  missing[name] = _G[name]
end
return tick, missing, customs
