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

pane-clock = Clock
pane-demo-http = Demo (HTTP)
demo-http-url = URL
demo-http-interval = Refresh interval (seconds)
demo-http-token = Access token
demo-http-detail = Line { $line } of { $count }

status-loading = Loading …
status-updated = As of { $time }

error-network = Data source unreachable
error-http-status = Data source reported error { $status }
error-invalid-data = Unexpected data from the data source
error-missing-secret = Credentials missing
