time-now = jetzt
time-in-minutes = in { $minutes } Min.
time-minutes-ago = vor { $minutes } Min.
time-in-hours = in { $hours } Std.
time-hours-ago = vor { $hours } Std.
time-in-days =
    { $days ->
        [one] in einem Tag
       *[other] in { $days } Tagen
    }
time-days-ago =
    { $days ->
        [one] vor einem Tag
       *[other] vor { $days } Tagen
    }

day-today = heute
day-tomorrow = morgen
day-yesterday = gestern

# $weekday: 1 is Monday
weekday-short =
    { $weekday ->
        [1] Mo.
        [2] Di.
        [3] Mi.
        [4] Do.
        [5] Fr.
        [6] Sa.
       *[7] So.
    }
month-long =
    { $month ->
        [1] Januar
        [2] Februar
        [3] März
        [4] April
        [5] Mai
        [6] Juni
        [7] Juli
        [8] August
        [9] September
        [10] Oktober
        [11] November
       *[12] Dezember
    }
# $weekday and $month: already translated by weekday-short and month-long
date-short = { $weekday }, { $day }. { $month }
