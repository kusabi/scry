-- Functions of the original that only calculate, and stand-ins that are easier to say in Lua. A limit on
-- instructions counts all of it, so none of it can keep the processor busy for long.
local native = ...

local pack, unpack, byte, char, sub, find = string.pack, string.unpack, string.byte, string.char, string.sub, string.find
local tointeger, modf, type, error, select, tostring = math.tointeger, math.modf, type, error, select, tostring

-- A number without what is behind the point.
local function whole(n)
  local number = tointeger(n)
  if number then return number end
  local part = modf(tonumber(n) or error("a number is needed", 3))
  return tointeger(part) or error("this number is too large", 3)
end

function bAnd(a, b) return whole(a) & whole(b) end
function bOr(a, b) return whole(a) | whole(b) end
function bXor(a, b) return whole(a) ~ whole(b) end
function bShl(a, b) return whole(a) << whole(b) end
function bShr(a, b) return whole(a) >> whole(b) end
function bNot(a) return ~whole(a) end
-- The bit at `top` says that it is below zero.
function signExtend(value, top)
  value, top = whole(value), whole(top)
  if value & (1 << top) ~= 0 then return value | (~0 << top) end
  return value
end
readShortInteger = readByte

-- Numbers and the bytes they are made of, the lowest first.
for name, size in pairs { word = 2, dword = 4, qword = 8 } do
  _G[name .. "ToByteTable"] = function(n) return { byte(pack("<i8", whole(n)), 1, size) } end
end
function floatToByteTable(n) return { byte(pack("<f", n), 1, 4) } end
function doubleToByteTable(n) return { byte(pack("<d", n), 1, 8) } end

-- `size` bytes of a table from `from` on as text, or nil when it has fewer.
local function text_of(bytes, from, size)
  from = from or 1
  local out = {}
  for i = 1, size do
    local value = bytes[from + i - 1]
    if value == nil then return nil end
    out[i] = char(whole(value) & 255)
  end
  return table.concat(out)
end
local function number_of(format, size)
  return function(bytes, from)
    local text = text_of(bytes, from, size)
    return text and (unpack(format, text))
  end
end
byteTableToQword = number_of("<i8", 8)
byteTableToFloat = number_of("<f", 4)
byteTableToDouble = number_of("<d", 8)
-- These take whether it may be below zero, and then where to start.
for name, size in pairs { Word = 2, Dword = 4 } do
  _G["byteTableTo" .. name] = function(bytes, signed, from)
    if type(signed) == "number" then signed, from = false, signed end
    local text = text_of(bytes, from, size)
    return text and (unpack((signed and "<i" or "<I") .. size, text))
  end
end

function string.startsWith(s, start) return sub(s, 1, #start) == start end
function string.endsWith(s, ending) return ending == "" or sub(s, -#ending) == ending end
function string.split(s, between)
  if type(between) ~= "string" or between == "" then error("split: what to split at is needed", 2) end
  local out, from = {}, 1
  while true do
    local start, stop = find(s, between, from, true)
    if not start then break end
    out[#out + 1] = sub(s, from, start - 1)
    from = stop + 1
  end
  out[#out + 1] = sub(s, from)
  return out
end

-- Only what a script has put there itself: nothing is loaded from anywhere.
local loaded, preload = {}, {}
package = setmetatable({ loaded = loaded, preload = preload }, {
  __index = function(_, part) native.deny("package." .. tostring(part)) end,
})
function require(name)
  local have = loaded[name]
  if have ~= nil then return have end
  local load = preload[name]
  if type(load) ~= "function" then native.deny("require of " .. tostring(name)) end
  have = load(name)
  if have == nil then have = true end
  loaded[name] = have
  return have
end

-- The original's scanner, as far as tables use it to find bytes.
soUnknownValue, soExactValue, soValueBetween, soBiggerThan, soSmallerThan = 0, 1, 2, 3, 4
rtRounded, rtExtremerounded, rtTruncated = 0, 1, 2
fsmNotAligned, fsmAligned, fsmLastDigits = 0, 1, 2

-- Methods are called with a dot or a colon: gives what comes after the object.
local function after(object, ...)
  if (...) == object then return select(2, ...) end
  return ...
end

function createMemScan()
  native.only_in_block("createMemScan")
  local scan, found, is_one = {}, {}, false
  function scan.setOnlyOneResult(...) is_one = after(scan, ...) and true or false end
  function scan.firstScan(...)
    local how, kind, _, pattern, _, from, to, flags, align, by = after(scan, ...)
    if how ~= soExactValue or kind ~= vtByteArray then native.deny("createMemScan for other than bytes") end
    from, to = from and whole(from), to and whole(to)
    -- As far as there can be: larger than a number of Lua's goes.
    if to and to < 0 then to = nil end
    found = native.scan(nil, pattern, flags, align, by, not is_one, from, to) or {}
  end
  function scan.waitTillDone() return true end
  function scan.getOnlyResult()
    if not is_one then error("getOnlyResult: only after setOnlyOneResult(true)", 2) end
    return found[1]
  end
  function scan.results() return found end
  function scan.destroy() found = {} end
  scan.Destroy, scan.free = scan.destroy, scan.destroy
  return scan
end
function createFoundList(scan)
  local list, places = { Count = 0, Address = {} }, nil
  function list.initialize()
    places = scan.results()
    list.Count = #places
    for i, at in ipairs(places) do list.Address[i - 1] = string.format("%08X", at) end
    list.Value = list.Address
  end
  function list.getCount() return list.Count end
  function list.getAddress(...) return list.Address[(after(list, ...))] end
  function list.deinitialize() list.Count, list.Address = 0, {} end
  function list.destroy() end
  list.Destroy, list.free = list.destroy, list.destroy
  return list
end
