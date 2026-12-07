# SPDX-FileCopyrightText: 2026 Florian Lorenzen
# SPDX-License-Identifier: MIT

time-now = now
time-in-minutes = in { $minutes } min
time-minutes-ago = { $minutes } min ago
time-in-hours = in { $hours } h
time-hours-ago = { $hours } h ago
time-in-days =
    { $days ->
        [one] in 1 day
       *[other] in { $days } days
    }
time-days-ago =
    { $days ->
        [one] 1 day ago
       *[other] { $days } days ago
    }

day-today = today
day-tomorrow = tomorrow
day-yesterday = yesterday

# $weekday: 1 is Monday
weekday-short =
    { $weekday ->
        [1] Mon
        [2] Tue
        [3] Wed
        [4] Thu
        [5] Fri
        [6] Sat
       *[7] Sun
    }
month-long =
    { $month ->
        [1] January
        [2] February
        [3] March
        [4] April
        [5] May
        [6] June
        [7] July
        [8] August
        [9] September
        [10] October
        [11] November
       *[12] December
    }
# $weekday and $month: already translated by weekday-short and month-long
date-short = { $weekday }, { $day } { $month }

day-and-time = { $day }, { $time }

pane-calendar = Calendar
calendar-calendars = Calendars
calendar-name = Name
calendar-url = Calendar address (ICS, enter webcal:// as https://)
calendar-color = Colour (empty: by position)
calendar-hide = Hide events whose title contains one of these words
calendar-untitled = (untitled)
calendar-source = Calendar: { $name }
# $date: already formatted by date-short
calendar-at = { $date }, { $time }

pane-departures = Departures
departures-stop = Stop
departures-lines = Only these lines, one per line (empty: all)
departures-directions = Only directions containing one of these words (empty: all)
departures-at = Departs { $time }
departures-late-at = Departs { $time } instead of { $planned }
departures-cancelled-at = Cancelled, planned { $time }
departures-track = Platform { $platform }
departures-stand = Stand { $platform }

pane-weather = Weather
weather-place = Place or address
weather-today = Today
weather-tomorrow = Tomorrow
# $weekday: already translated by weekday-short
weather-day = { $weekday } { $day }
weather-feels-like = feels like { $temperature }
weather-gusts = gusts { $speed }
weather-day-temperatures = High { $max }, low { $min }
weather-day-precipitation = Precipitation { $amount }, probability { $probability }
# $direction: a compass point, n, ne, e, se, s, sw, w or nw; empty when unknown
weather-day-wind =
    { $direction ->
        [n] Wind from the north
        [ne] Wind from the northeast
        [e] Wind from the east
        [se] Wind from the southeast
        [s] Wind from the south
        [sw] Wind from the southwest
        [w] Wind from the west
        [nw] Wind from the northwest
       *[other] Wind
    } up to { $speed }, gusts up to { $gusts }
weather-day-sunshine = Sunshine { $hours } h
weather-day-uv = UV index { $index }
weather-day-sun = Sunrise { $sunrise }, sunset { $sunset }
# $from and $to: a time, with the day when it is not today
weather-warning-from-to = { $from } until { $to }
weather-warning-from = from { $from }
weather-warning-until = until { $to }
# $code: a WMO weather code
weather-condition =
    { $code ->
        [0] Clear
        [1] Mainly clear
        [2] Partly cloudy
        [3] Overcast
        [45] Fog
        [48] Freezing fog
        [51] Light drizzle
        [53] Drizzle
        [55] Heavy drizzle
        [56] Light freezing drizzle
        [57] Freezing drizzle
        [61] Light rain
        [63] Rain
        [65] Heavy rain
        [66] Light freezing rain
        [67] Freezing rain
        [71] Light snow
        [73] Snow
        [75] Heavy snow
        [77] Snow grains
        [80] Light rain showers
        [81] Rain showers
        [82] Violent rain showers
        [85] Snow showers
        [86] Heavy snow showers
        [95] Thunderstorm
        [96] Thunderstorm with hail
        [99] Severe thunderstorm with hail
       *[other] Unknown
    }

pane-clock = Clock
pane-demo-http = Demo (HTTP)
demo-http-url = URL
demo-http-interval = Refresh interval (seconds)
demo-http-token = Access token
demo-http-detail = Line { $line } of { $count }

pane-webuntis = Timetable (WebUntis)
webuntis-server = Server, like https://school.webuntis.com
webuntis-school = School name (as in the WebUntis address after school=)
webuntis-username = User name
webuntis-password = Password
webuntis-class = Class (empty: the user’s class)
webuntis-lesson = Lesson
webuntis-period = Period { $first }
webuntis-periods = Periods { $first }–{ $last }
webuntis-room = Room { $room }
webuntis-room-changed = Room { $room } instead of { $original }
webuntis-teacher = Teacher { $teacher }
webuntis-teacher-changed = Teacher { $teacher } instead of { $original }
webuntis-classes = Classes: { $classes }
webuntis-cancelled = Cancelled
webuntis-changed = Changed

pane-dsbmobile = Substitution plan (DSBmobile)
dsbmobile-username = User name
dsbmobile-password = Password
dsbmobile-classes = Classes, one per line, like 5A (also plan sections like dal)
dsbmobile-line = { $date }, { $period }: { $subject } { $changes }
dsbmobile-no-changes = { $date }: no changes
dsbmobile-no-plan = No substitution plan published
dsbmobile-period = period { $first }
dsbmobile-periods = periods { $first }–{ $last }
dsbmobile-group = Class { $group }
dsbmobile-cancelled = cancelled
dsbmobile-changed = changed
dsbmobile-subject-changed = instead of { $original }
dsbmobile-room = room { $room }
dsbmobile-room-changed = room { $room } instead of { $original }
dsbmobile-teacher = substitute { $teacher }

status-loading = Loading …
status-updated = As of { $time }

error-network = Data source unreachable
error-http-status = Data source reported error { $status }
error-invalid-data = Unexpected data from the data source
error-missing-secret = Credentials missing
error-refused = The data source refused the request (credentials or permission)

config-invalid-id = 1–32 characters: a–z, 0–9 and -, not starting with -
config-empty = Must not be empty
config-not-text = Must be a text
config-not-list = Must be a list of texts
config-not-records = Must be a list of entries
config-not-picked = Please pick one of the search results
config-version = Must be { $version }
config-unknown-time-zone = Unknown time zone, expected a name like Europe/Berlin
config-integer-range = Whole number from { $min } to { $max }
config-select = One of: { $options }
config-invalid-url = Not a valid http or https address
config-required = Required
config-duplicate-page-id = This page ID exists already
config-duplicate-pane-id = This pane ID exists already
config-duplicate-user = This user name exists already
config-not-argon2 = Must be an argon2id hash
config-unknown-pane-type = Unknown pane type
config-unknown-setting = Unknown setting
config-a-secret = A secret, belongs in secrets.toml
config-not-a-secret = Not a secret, belongs in config.toml
config-invalid = Invalid: { $details }
