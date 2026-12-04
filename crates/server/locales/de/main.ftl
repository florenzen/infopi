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

day-and-time = { $day }, { $time }

pane-clock = Uhr
pane-demo-http = Demo (HTTP)
demo-http-url = Adresse
demo-http-interval = Abfrageintervall (Sekunden)
demo-http-token = Zugangstoken
demo-http-detail = Zeile { $line } von { $count }

status-loading = Wird geladen …
status-updated = Stand: { $time }

error-network = Datenquelle nicht erreichbar
error-http-status = Datenquelle meldet Fehler { $status }
error-invalid-data = Unerwartete Daten von der Datenquelle
error-missing-secret = Zugangsdaten fehlen

config-invalid-id = 1–32 Zeichen: a–z, 0–9 und -, nicht mit - am Anfang
config-empty = Darf nicht leer sein
config-not-text = Muss ein Text sein
config-not-list = Muss eine Liste von Texten sein
config-version = Muss { $version } sein
config-unknown-time-zone = Unbekannte Zeitzone, erwartet wird ein Name wie Europe/Berlin
config-integer-range = Ganze Zahl von { $min } bis { $max }
config-select = Eine von: { $options }
config-invalid-url = Keine gültige http- oder https-Adresse
config-required = Pflichtfeld
config-duplicate-page-id = Diese Seiten-ID gibt es schon
config-duplicate-pane-id = Diese Bereichs-ID gibt es schon
config-duplicate-user = Diesen Benutzernamen gibt es schon
config-not-argon2 = Muss ein argon2id-Hash sein
config-unknown-pane-type = Unbekannter Bereichstyp
config-unknown-setting = Unbekannte Einstellung
config-a-secret = Ein Geheimnis, gehört in secrets.toml
config-not-a-secret = Kein Geheimnis, gehört in config.toml
config-invalid = Ungültig: { $details }
