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

pane-calendar = Kalender
calendar-calendars = Kalender
calendar-name = Name
calendar-url = Adresse des Kalenders (ICS, webcal:// als https:// eintragen)
calendar-color = Farbe (leer: nach Reihenfolge)
calendar-hide = Termine ausblenden, deren Titel eines dieser Wörter enthält
calendar-untitled = (ohne Titel)
calendar-source = Kalender: { $name }
# $date: already formatted by date-short
calendar-at = { $date }, { $time }

pane-departures = Abfahrten
departures-stop = Haltestelle
departures-lines = Nur diese Linien, eine pro Zeile (leer: alle)
departures-directions = Nur Richtungen, die eines dieser Wörter enthalten (leer: alle)
departures-at = Abfahrt { $time }
departures-late-at = Abfahrt { $time } statt { $planned }
departures-cancelled-at = Fällt aus, geplant { $time }
departures-track = Gleis { $platform }
departures-stand = Steig { $platform }

pane-clock = Uhr
pane-demo-http = Demo (HTTP)
demo-http-url = Adresse
demo-http-interval = Abfrageintervall (Sekunden)
demo-http-token = Zugangstoken
demo-http-detail = Zeile { $line } von { $count }

pane-webuntis = Stundenplan (WebUntis)
webuntis-server = Server, etwa https://schule.webuntis.com
webuntis-school = Schulname (wie in der WebUntis-Adresse nach school=)
webuntis-username = Benutzername
webuntis-password = Passwort
webuntis-class = Klasse (leer: die Klasse des Benutzers)
webuntis-lesson = Unterricht
webuntis-period = { $first }. Stunde
webuntis-periods = { $first }.–{ $last }. Stunde
webuntis-room = Raum { $room }
webuntis-room-changed = Raum { $room } statt { $original }
webuntis-teacher = Lehrkraft { $teacher }
webuntis-teacher-changed = Lehrkraft { $teacher } statt { $original }
webuntis-classes = Klassen: { $classes }
webuntis-cancelled = Entfällt
webuntis-changed = Geändert

pane-dsbmobile = Vertretungsplan (DSBmobile)
dsbmobile-username = Benutzername
dsbmobile-password = Passwort
dsbmobile-classes = Klassen, eine pro Zeile, wie 5A (auch Abschnitte des Plans wie dal)
dsbmobile-line = { $date }, { $period }: { $subject } { $changes }
dsbmobile-no-changes = { $date }: keine Änderungen
dsbmobile-no-plan = Kein Vertretungsplan veröffentlicht
dsbmobile-period = { $first }. Stunde
dsbmobile-periods = { $first }.–{ $last }. Stunde
dsbmobile-group = Klasse { $group }
dsbmobile-cancelled = entfällt
dsbmobile-changed = geändert
dsbmobile-subject-changed = statt { $original }
dsbmobile-room = Raum { $room }
dsbmobile-room-changed = Raum { $room } statt { $original }
dsbmobile-teacher = Vertretung { $teacher }

status-loading = Wird geladen …
status-updated = Stand: { $time }

error-network = Datenquelle nicht erreichbar
error-http-status = Datenquelle meldet Fehler { $status }
error-invalid-data = Unerwartete Daten von der Datenquelle
error-missing-secret = Zugangsdaten fehlen
error-refused = Die Datenquelle hat die Anfrage abgelehnt (Zugangsdaten oder Berechtigung)

config-invalid-id = 1–32 Zeichen: a–z, 0–9 und -, nicht mit - am Anfang
config-empty = Darf nicht leer sein
config-not-text = Muss ein Text sein
config-not-list = Muss eine Liste von Texten sein
config-not-records = Muss eine Liste von Einträgen sein
config-not-picked = Bitte aus den Suchergebnissen wählen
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
