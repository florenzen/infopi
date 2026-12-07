# SPDX-FileCopyrightText: 2026 Florian Lorenzen
# SPDX-License-Identifier: MIT

app-title = Infokiosk
app-subtitle = Administration
language = Language
status-loading = Loading …
save = Save
cancel = Cancel
add = Add
move-up = Move up
move-down = Move down
language-de = Deutsch
language-en = English

nav-label = Navigation
nav-pages = Pages
nav-settings = Settings
nav-users = Users
nav-password = Password
nav-logout = Log out

home-server = Server
home-version = Version { $version }, display API v{ $api }

overview-title = Pages
overview-no-pages = No pages yet. The display shows nothing until a page with a pane is added.
overview-disabled = hidden
overview-edit-page = Edit
overview-delete-page = Delete
overview-add-pane = Add a pane
overview-add-page = Add a page
page-title = Title
page-enabled = Shown on the display

settings-title = Settings
settings-language = Language of the display
settings-time-zone = Time zone
settings-time-zone-hint = Type to search, like “Berlin”.
settings-blank-timeout = Blank the screen after (seconds)
settings-blank-timeout-hint = When nobody touched the screen for this long.
settings-saved = Saved. The display shows the change right away.

pane-add-title = Add a pane
pane-type = Type
pane-choose-type = Choose a type …
pane-unknown-type = This pane’s type is not known to the server.
pane-new-title = New pane
pane-edit-title = Pane
pane-title = Title
pane-title-hint = Optional, the type’s name otherwise.
pane-enabled = Shown on the display
pane-page = Page
pane-list-hint = One entry per line.
pane-record-add = Add entry
pane-record-remove = Remove entry
pane-search = Search
pane-search-placeholder = Enter a name
pane-search-none = Nothing found
pane-search-nothing = Nothing picked yet
pane-secret-set = (set, hidden)
pane-secret-keep = Stays as it is when left empty.
pane-secret-unset = Not set.
pane-secret-clear = Remove the stored value
pane-delete = Delete
pane-delete-confirm = Delete this pane?

login-title = Log in
login-username = User name
login-password = Password
login-submit = Log in
login-certificate-title = Certificate
login-certificate-text = For the browser to trust this infokiosk without a warning, install the certificate of the local certificate authority once on each device.
login-certificate-link = Download the certificate (ca.crt)

password-title = Change password
password-forced = Please set a new password before you continue.
password-current = Current password
password-new = New password
password-repeat = Repeat the new password
password-rules = At least { $min } characters, not the user name.
password-submit = Change password
password-changed = The password was changed. Other devices are logged out now.

users-title = Users
users-you = you
users-must-change = must change password
users-remove = Remove
users-remove-confirm = Remove user “{ $name }”?
users-add-title = Add a user
users-name = User name
users-name-rules = Lowercase letters, digits and hyphens, at most 32 characters.
users-initial-password = First password
users-initial-password-hint = Has to be changed at the first login.
users-add = Add
users-added = “{ $name }” was added.

error-network = Server not reachable
error-not-found = Not found
error-unauthorized = Not logged in
error-password-change-required = Please change the password first.
error-forbidden-origin = Request from a foreign page refused
error-wrong-credentials = Wrong user name or password
error-rate-limited = Too many failed attempts. Please try again in { $minutes } { $minutes ->
        [one] minute
       *[other] minutes
    }.
error-invalid = Please check the marked fields.
error-wrong-password = Wrong password
error-password-too-short = At least { $min } characters
error-password-too-long = At most { $max } characters
error-password-is-name = Must not be the user name
error-password-unchanged = Must differ from the current password
error-password-mismatch = The two passwords differ
error-invalid-user-name = Only lowercase letters, digits and hyphens, at most 32 characters
error-user-exists = This user exists already
error-no-such-user = There is no such user
error-last-user = The last user cannot be removed
error-page-not-empty = Only empty pages can be deleted
error-no-such-page = This page does not exist (anymore)
error-no-such-pane = This pane does not exist (anymore)
error-search-failed = The search did not work, please try again later
error-internal = Internal server error, details in the server log
error-unknown = Unknown error

not-found-title = Page not found
not-found-back = Back to the start page
