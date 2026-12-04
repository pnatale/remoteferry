# Privacy dell'app e note per la revisione

## Privacy dell'app (App Store Connect → Privacy dell'app)

Cosa fa l'app iOS, verificato nel codice:
- Si registra al servizio di collegamento (connect.remoteferry.com) con un **ID dispositivo** generato
  dall'app e la sua chiave pubblica. Nessun account, nome, mail o numero di telefono.
- Il server vede l'indirizzo IP per instradare le connessioni (non è una categoria a sé nel modulo Apple).
- Schermo, mouse, tastiera, chat e appunti viaggiano **cifrati da un capo all'altro**: lo sviluppatore non li
  può leggere, quindi per Apple non sono "raccolti".
- Contatti recenti e rubrica restano sul dispositivo; le password salvate nel Portachiavi del dispositivo.
- Nessun SDK di statistiche, pubblicità o crash report.

Risposte:
1. "Tu o i tuoi partner raccogliete dati da questa app?" → **Sì**
2. Tipi di dati → solo **Identificatori → ID dispositivo**
3. Per "ID dispositivo":
   - Utilizzo → **Funzionalità dell'app**
   - Collegato all'identità dell'utente? → **No** (nessun account)
   - Usato per il tracciamento? → **No**

URL privacy policy: https://remoteferry.com/privacy.html

## Note per la revisione (Informazioni sulla revisione dell'app)

Il revisore deve potersi collegare a un computer vero. Prima di inviare:
1. Su un computer che resterà acceso durante la revisione (anche giorni), installa RemoteFerry 0.1.6+.
2. Imposta l'**accesso non presidiato** con una password fissa, da usare solo per la revisione.
3. Metti sullo schermo qualcosa di innocuo (desktop pulito, nessun dato personale o di clienti).
4. Dopo l'approvazione cambia o togli la password.

Accesso: nessun login richiesto (lascia vuoti nome utente e password del modulo, togli la spunta
"Accesso richiesto").

Testo da incollare (inglese, compila ID e password):

> RemoteFerry is a remote desktop viewer: it controls a computer that runs the free RemoteFerry app
> for macOS, Windows or Linux (https://remoteferry.com). No account is needed.
>
> To try it, we keep a test computer online for you:
> 1. Open the app and tap "Ho capito" (Got it) on the gestures screen.
> 2. Type the ID **___ ___ ___** in "ID del partner" and tap "Connetti" (Connect).
> 3. Enter the password **________** and tap "Connetti".
>
> In the session: one finger moves the pointer like a trackpad, tap = click, long press = right click,
> two fingers scroll, pinch zooms. The toolbar opens the keyboard, special keys, the View menu (show
> pointer, fill screen, clipboard), the chat and the quality menu; the orange X ends the session.
> Leaving the app while connected keeps the session in Picture in Picture (background audio mode is
> used only for that, the app plays no audio).
>
> The app's interface is in Italian.

## Prima di premere "Invia per la revisione"

- [ ] Build 1 (0.1.7) scelta nella versione
- [ ] Screenshot iPhone 6,9" (cartella `screenshots/iphone-*`) e iPad 13" (`screenshots/ipad-*`)
- [ ] Testi da `scheda.md`, privacy da qui sopra, età 4+, prezzo gratis
- [ ] Disponibilità: **senza la Francia** (alla domanda sulla crittografia hai risposto che non sarà
      distribuita in Francia; per includerla serve la dichiarazione all'ANSSI)
- [ ] Computer di prova acceso, ID e password nelle note
- [ ] Desktop 0.1.7 pubblicato, se vuoi che appunti e accenti funzionino da subito per tutti
