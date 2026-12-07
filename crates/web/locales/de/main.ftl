# SPDX-FileCopyrightText: 2026 Florian Lorenzen
# SPDX-License-Identifier: MIT

app-title = Infokiosk
app-subtitle = Verwaltung
language = Sprache
save = Speichern
cancel = Abbrechen
add = Hinzufügen
move-up = Nach oben
move-down = Nach unten
language-de = Deutsch
language-en = English
status-loading = Wird geladen …

nav-label = Navigation
nav-pages = Seiten
nav-settings = Einstellungen
nav-users = Benutzer
nav-password = Passwort
nav-logout = Abmelden

home-server = Server
home-version = Version { $version }, Display-API v{ $api }

overview-title = Seiten
overview-no-pages = Noch keine Seiten. Die Anzeige bleibt leer, bis eine Seite mit einem Element angelegt ist.
overview-disabled = ausgeblendet
overview-edit-page = Bearbeiten
overview-delete-page = Löschen
overview-add-pane = Element hinzufügen
overview-add-page = Seite hinzufügen
page-title = Titel
page-enabled = Auf der Anzeige zeigen

settings-title = Einstellungen
settings-language = Sprache der Anzeige
settings-time-zone = Zeitzone
settings-time-zone-hint = Zum Suchen tippen, etwa „Berlin“.
settings-blank-timeout = Bildschirm abschalten nach (Sekunden)
settings-blank-timeout-hint = Wenn so lange niemand den Bildschirm berührt hat.
settings-saved = Gespeichert. Die Anzeige übernimmt die Änderung sofort.

pane-add-title = Element hinzufügen
pane-type = Art
pane-choose-type = Art wählen …
pane-unknown-type = Die Art dieses Elements kennt der Server nicht.
pane-new-title = Neues Element
pane-edit-title = Element
pane-title = Titel
pane-title-hint = Optional, sonst der Name der Art.
pane-enabled = Auf der Anzeige zeigen
pane-page = Seite
pane-list-hint = Ein Eintrag pro Zeile.
pane-record-add = Eintrag hinzufügen
pane-record-remove = Eintrag entfernen
pane-search = Suchen
pane-search-placeholder = Namen eingeben
pane-search-none = Nichts gefunden
pane-search-nothing = Noch nichts gewählt
pane-secret-set = (gesetzt, verborgen)
pane-secret-keep = Bleibt unverändert, wenn das Feld leer bleibt.
pane-secret-unset = Nicht gesetzt.
pane-secret-clear = Gespeicherten Wert entfernen
pane-delete = Löschen
pane-delete-confirm = Dieses Element löschen?

login-title = Anmelden
login-username = Benutzername
login-password = Passwort
login-submit = Anmelden
login-certificate-title = Zertifikat
login-certificate-text = Damit der Browser diesem Infokiosk ohne Warnung vertraut, installiere einmal pro Gerät das Zertifikat der lokalen Zertifizierungsstelle.
login-certificate-link = Zertifikat herunterladen (ca.crt)

password-title = Passwort ändern
password-forced = Bitte lege ein neues Passwort fest, bevor es weitergeht.
password-current = Aktuelles Passwort
password-new = Neues Passwort
password-repeat = Neues Passwort wiederholen
password-rules = Mindestens { $min } Zeichen, nicht der Benutzername.
password-submit = Passwort ändern
password-changed = Das Passwort wurde geändert. Andere Geräte sind jetzt abgemeldet.

users-title = Benutzer
users-you = du
users-must-change = muss Passwort ändern
users-remove = Entfernen
users-remove-confirm = Benutzer „{ $name }“ entfernen?
users-add-title = Benutzer hinzufügen
users-name = Benutzername
users-name-rules = Kleinbuchstaben, Ziffern und Bindestriche, höchstens 32 Zeichen.
users-initial-password = Erstes Passwort
users-initial-password-hint = Muss bei der ersten Anmeldung geändert werden.
users-add = Hinzufügen
users-added = „{ $name }“ wurde hinzugefügt.

error-network = Server nicht erreichbar
error-not-found = Nicht gefunden
error-unauthorized = Nicht angemeldet
error-password-change-required = Bitte zuerst das Passwort ändern.
error-forbidden-origin = Anfrage von einer fremden Seite abgelehnt
error-wrong-credentials = Benutzername oder Passwort falsch
error-rate-limited = Zu viele Fehlversuche. Bitte in { $minutes } { $minutes ->
        [one] Minute
       *[other] Minuten
    } erneut versuchen.
error-invalid = Bitte die markierten Felder prüfen.
error-wrong-password = Passwort falsch
error-password-too-short = Mindestens { $min } Zeichen
error-password-too-long = Höchstens { $max } Zeichen
error-password-is-name = Darf nicht der Benutzername sein
error-password-unchanged = Muss sich vom aktuellen Passwort unterscheiden
error-password-mismatch = Die beiden Passwörter stimmen nicht überein
error-invalid-user-name = Nur Kleinbuchstaben, Ziffern und Bindestriche, höchstens 32 Zeichen
error-user-exists = Diesen Benutzer gibt es schon
error-no-such-user = Diesen Benutzer gibt es nicht
error-last-user = Der letzte Benutzer kann nicht entfernt werden
error-page-not-empty = Nur leere Seiten können gelöscht werden
error-no-such-page = Diese Seite gibt es nicht (mehr)
error-no-such-pane = Dieses Element gibt es nicht (mehr)
error-search-failed = Die Suche hat nicht geklappt, bitte später noch einmal versuchen
error-internal = Interner Serverfehler, Details im Server-Log
error-unknown = Unbekannter Fehler

not-found-title = Seite nicht gefunden
not-found-back = Zur Startseite
