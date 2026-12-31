param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Passwords: kept, found again, filled in, made for new accounts and looked over. Nothing
# here asks Windows who is there, because nobody would answer.
$rows = "[...document.querySelectorAll('.vault > li')]"
$pop = "!document.getElementById('pop-logins').hidden && document.querySelector('#logins-list .text').firstChild.textContent"
function Add([int]$Site, [string]$User, [string]$Password) { Send-Command @{ cmd = 'add_password'; url = (Site $Site ''); username = $User; password = $Password } }
# Focus moves only in a window that has it, which one out of sight never does.
function Enter-Field([int]$Site, [string]$Field) { In-Site $Site "$Field.dispatchEvent(new FocusEvent('focusin', { bubbles: true, composed: true })); 1" | Out-Null }
function Press-First { In-Interface "document.querySelector('#logins-list button').dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true })); 1" | Out-Null }

Start-Browser
Set-Settings @{ https_upgrade_enabled = $false }
Send-Command @{ cmd = 'open_builtin'; page = 'passwords'; section = '' }
Wait-Equal 'an empty page says what to do' { In-Interface "!document.getElementById('passwords-empty').hidden && document.getElementById('passwords-empty').textContent.startsWith('No passwords yet')" } True

In-Interface "document.getElementById('btn-password-add').click(); document.getElementById('password-url').value = '$(Site 4 '')'; document.getElementById('password-user').value = 'ada'; document.getElementById('password-make').click(); 1" | Out-Null
Wait-Equal 'the form makes a password' { In-Interface "document.getElementById('password-value').value.length" } 20
$made = In-Interface "document.getElementById('password-value').value"
In-Interface "document.querySelector('#password-form [type=submit]').click(); 1" | Out-Null
Wait-Equal 'it is in the list' { In-Interface "$rows.map((r) => r.querySelector('.text').textContent).join()" } "127.0.0.4:${SitePort}ada"
Assert-Equal 'and not in the page' (In-Interface "document.getElementById('passwords').textContent.includes(CSS.escape('$($made.Replace('\','\\').Replace("'","\'"))'))") False

Add 5 'eve' 'nR8!xQw2#Lm5vBz9'; Add 6 'eve' 'nR8!xQw2#Lm5vBz9'; Add 7 'bob' 'password1'
Wait-Equal 'the check-up counts what to change' { In-Interface "document.querySelector('#passwords-parts .alert')?.textContent" } 3
In-Interface "document.getElementById('passwords-filter').value = 'eve'; document.getElementById('passwords-filter').dispatchEvent(new Event('input')); 1" | Out-Null
Assert-Equal 'the search finds by name' (In-Interface "$rows.length") 2
Send-Command @{ cmd = 'open_builtin'; page = 'passwords'; section = 'checkup' }
Wait-Equal 'and says what is wrong' { In-Interface "[document.getElementById('checkup-title').textContent, document.querySelectorAll('#reused-list ul').length, document.querySelectorAll('#reused-list li').length, document.querySelectorAll('#weak-list li').length].join(' ')" } '3 passwords to change 1 2 1'
Send-Command @{ cmd = 'open_builtin'; page = 'passwords'; section = 'generator' }
Wait-Equal 'a password by itself' { In-Interface "document.getElementById('made-password').textContent.length" } 20
In-Interface "document.getElementById('made-signs').click(); document.getElementById('made-digits').click(); const l = document.getElementById('made-length'); l.value = 40; l.oninput(); 1" | Out-Null
Wait-Equal 'as long and as plain as wanted' { In-Interface "/^[a-z]{40}$/i.test(document.getElementById('made-password').textContent)" } True

# Nobody has shown Windows who they are.
$id = 1
Send-Command @{ cmd = 'edit_password'; id = $id; url = (Site 4 ''); username = 'mallory'; password = 'x'; note = '' }
Wait-Equal 'a change without a look at it is refused' { In-Interface "document.getElementById('pop-toast').textContent" } 'That took a while. Open the password again to change it'

Open-Tab 4 '/login'
Enter-Field 4 "document.querySelector('[name=username]')"
Wait-Equal 'a login is offered' { In-Interface $pop } 'ada'
Press-First
Wait-Equal 'and filled in' { In-Site 4 "[...document.querySelectorAll('input')].map((i) => i.value).join(' ')" } "ada $made"

Open-Tab 5 '/login-parts'
Enter-Field 5 "document.querySelector('x-form').shadowRoot.querySelector('[type=password]')"
Wait-Equal 'in a form of closed parts too' { In-Interface $pop } 'eve'
Press-First
Wait-Equal 'and filled in' { In-Site 5 "[...document.querySelector('x-form').shadowRoot.querySelectorAll('input')].map((i) => i.value).join(' ')" } 'eve nR8!xQw2#Lm5vBz9'

Open-Tab 8 '/step1'
In-Site 8 "document.querySelector('input').value = 'zoe'; document.querySelector('button').click(); 1" | Out-Null
Wait-Equal 'the name first' { In-Site 8 'document.title' } 'Step 2'
In-Site 8 "document.querySelector('input').value = 'Kd83!mmQ_x'; document.querySelector('button').click(); 1" | Out-Null
Wait-Equal 'then the password: both are offered to be saved' { In-Interface "!document.getElementById('pop-save').hidden && document.getElementById('save-user').textContent" } 'zoe'
In-Interface "document.getElementById('save-yes').click(); 1" | Out-Null

Open-Tab 9 '/signup'
Enter-Field 9 "document.querySelectorAll('input')[1]"
Wait-Equal 'a new account gets a new password' { In-Interface "$pop" } 'Use a strong password'
Press-First
Wait-Equal 'in both fields and no longer than allowed' { In-Site 9 "(([a, b]) => a.length + ' ' + (a === b))([...document.querySelectorAll('[type=password]')].map((i) => i.value))" } '16 true'
# Its last words get lost, as they do on a computer that is busy: it finds them too old.
In-Site 9 "window.clock = 0; Date.now = () => (clock += 1e9); 1" | Out-Null
In-Site 9 "document.querySelector('[name=email]').value = 'new@example.com'; document.querySelector('button').click(); 1" | Out-Null
Send-Command @{ cmd = 'open_builtin'; page = 'passwords'; section = '' }
Wait-Equal 'and is saved under the name that was sent' { In-Interface "$rows.map((r) => r.textContent).join().includes('127.0.0.9:${SitePort}new@example.com')" } True
Assert-Equal 'without another question' (In-Interface "document.getElementById('pop-save').hidden") True

Open-Tab 4 '/change'
Enter-Field 4 "document.querySelectorAll('input')[1]"
Wait-Equal 'a changed password is made as well' { In-Interface "$pop" } 'Use a strong password'
Press-First
Wait-Equal 'and leaves the field of the old one alone' { In-Site 4 "(([a, b, c]) => (a === '') + ' ' + (b.length > 15 && b === c))([...document.querySelectorAll('input')].map((i) => i.value))" } 'true true'

Send-Command @{ cmd = 'delete_all_passwords' }
Send-Command @{ cmd = 'open_builtin'; page = 'passwords'; section = '' }
Wait-Equal 'all of them can be deleted' { In-Interface "$rows.length" } 0
Stop-Browser
Assert-Equal 'no password is in the files as it is' (@(Get-ChildItem $Data -File -Filter '*.db*' | Where-Object { [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($_.FullName)).Contains('nR8!xQw2#Lm5vBz9') }).Count) 0
Complete-Test
