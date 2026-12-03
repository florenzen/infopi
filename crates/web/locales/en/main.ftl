app-title = Infokiosk
app-subtitle = Administration
language = Language
status-loading = Loading …

nav-label = Navigation
nav-home = Home
nav-users = Users
nav-password = Password
nav-logout = Log out

home-server = Server
home-version = Version { $version }, display API v{ $api }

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
error-internal = Internal server error, details in the server log
error-unknown = Unknown error

not-found-title = Page not found
not-found-back = Back to the start page
