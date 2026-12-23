# User guide

In this guide, a text in bold is a text of the English interface.

## 1. Before you start

TSStoat is an unofficial client, not affiliated with Stoat or Signal. It has had no external audit.

- Stoat always sees who speaks to whom, when, the approximate size and the members of groups.
- Server channels and clear conversations are not protected.
- A compromised computer, a malicious browser extension or a contact who copies your messages are not covered.

Advice: use a browser profile without extensions.

## 2. First launch

1. Start `tsstoat`. The interface opens in your browser.
2. Read the limits. Click **I have read these limits**.
3. Choose a passphrase of 12 characters or more. TSStoat refuses a passphrase that is too easy to guess. The button **Suggest a passphrase** makes a good one.
4. Write this passphrase in a safe place. Nobody can recover it. If you lose it, your local data is lost.
5. Click **Create the vault**.
6. To hide your IP address from Stoat, choose **Through Tor** now, before you log in (section 17).
7. Enter your Stoat e-mail and password. Click **Log in**.
8. If your account has two-step verification, enter the code.

TSStoat does not create Stoat accounts. Use the official client for this.

You can also click **Use a session token**. A token gives full access to your account: do not show it to anyone.

Keep the program open in the terminal. If you close it, the interface stops. Press Enter in the terminal to open the interface again. Press Ctrl+C to stop.

## 3. Lock

- Click **Lock** when you leave your computer.
- TSStoat also locks itself after 15 minutes without activity. You can change this time in **Settings**, then **General**.

When it locks, the program erases the keys from its memory, closes the connection and empties the page.

## 4. Talk

- Enter sends the message. Shift+Enter starts a new line.
- Arrow up, in an empty text area, edits your last message.
- Escape cancels a reply or an edit.
- Put the mouse on a message to see its actions.
- With the keyboard, the Tab key reaches each button.

**Search** looks in your encrypted history and in the clear messages that are already loaded. Stoat does not see this search. **Also search on the instance (it sees your search)** sends your words to Stoat.

TSStoat removes the metadata of images before it sends them: place, date and device. If the format is not supported, a warning shows before you send. To keep the metadata, check **Keep image metadata (place, device)**.

TSStoat does not support calls. Use the official client.

## 5. Understand the badge

The badge is always visible near the text area. It is about the **next** message.

| Badge | Meaning |
|---|---|
| **Not encrypted** | Stoat can read the message |
| **Encrypted, not verified** | Stoat cannot read the message, unless somebody sat between you at first contact |
| **Encrypted and verified** | The message is encrypted, and you have compared your safety numbers |

The panel **Who can read?**, on the right, says the same in one sentence. In a narrow window, click the badge at the top of the conversation to open it. The orders of the encryption are in this panel: **Enable encryption**, **Safety number** and **Disappearing messages**.

An encrypted conversation never goes back to clear by itself. If the encryption fails, the message is not sent.

## 6. Encrypt a conversation

Both people must use TSStoat.

1. Open the conversation. In the panel **Who can read?**, click **Enable encryption**.
2. Wait for the answer of the other person. Before they agree, the conversation stays in clear.
3. The other person clicks **Accept**.
4. Compare your safety numbers (section 7).

The offer expires after 7 days. You can click **Cancel the offer** before.

For a group:

1. Each member clicks **Enable encryption**. The group stays in clear while a person is missing. The interface shows who is missing.
2. When everybody is ready, check the list of members. Click **Confirm these members**.

In a group, the offer expires after 30 days. An encrypted group cannot go back to clear. To talk in clear, create another group.

To stop in a conversation of two people, click **End encryption** in the settings of the conversation. The other person must agree.

Stoat can still read the old clear messages. The encryption protects only the messages that follow.

## 7. Verify a contact

The verification proves that nobody sits between you.

1. In the panel **Who can read?**, click **Safety number**.
2. Call the other person, or meet them. Do not use Stoat for this step.
3. Compare the 60 digits. You can also import an image of their QR code with **Compare with an image of a QR code**.
4. If everything is the same, click **Mark as verified**.

If the numbers are different, do not mark this contact. Somebody can read your messages.

## 8. When the key of a contact changes

TSStoat blocks sending and shows an alert. Possible causes:

- the person installed TSStoat again;
- they revoked a stolen device;
- somebody intercepts the conversation.

1. Ask the person what happened, by another channel than Stoat.
2. Compare your numbers again.
3. If the person changed nothing, click **Keep the old key**.
4. Use **Accept the new key without verification** only if you accept this risk.

In a group, a new member also blocks sending. The list of members comes from Stoat, and Stoat can lie. Confirm only the people that you expect.

If Stoat suddenly shows another person in an encrypted conversation, sending is also blocked. Tell your contact by another channel.

## 9. Unreadable messages and disappearing messages

- **Unreadable message: unknown session.** Click **Renew the session**. TSStoat sends nothing before your click. The other person must then click **Accept**.
- A message that arrived in clear in an encrypted conversation has a red alert. Do not trust its content: the instance can have written it.
- **Disappearing messages** erases the local copies after the time that you choose. The encrypted copy stays on the server. Your contact can also keep a copy.

## 10. Devices

You can have 5 devices. The new device must be a new installation, connected to the same Stoat account, without an encrypted conversation. To add it:

1. On the new device, open **Settings**, then **Devices**. Click **Link this device to an existing account**. Copy the text that it shows.
2. On the old device, paste this text. Click **Create the link package**.
3. Carry the file yourself, for example on a USB stick. Do not send it through Stoat.
4. On the new device, import the file.
5. Compare the digits of the two devices. If they are different, cancel.

To take away a device that you no longer use, click **Remove**. Each contact learns it with your next encrypted message. Until then, the removed device can still read their new messages.

A stolen device knows your identity key. Click **Stolen or lost** from another device. TSStoat then creates a new identity, and your contacts get an alert.

## 11. Backups

1. Open **Settings**, then **Backup**.
2. Choose a passphrase for the backup. Click **Export a backup**.
3. Keep the file and the passphrase in two different places.

The backup holds your identities, your verified contacts, your settings and your encrypted history. It holds no session. After a restore, your key exchanges start again.

To restore, use a new installation, connected to the same Stoat account, without an encrypted conversation:

1. Click **Backup file** and choose the file.
2. Write the passphrase of the backup. Click **Check the file**.
3. Check the account and the date. Click **Restore a backup**.

The restore removes the devices of the backup. If your other devices still work, check **My other devices still work: keep them**.

You can also do this work in a terminal, without the network. Stop TSStoat first.

1. To export, run `tsstoat backup export backup.age`.
2. To restore, sign in once with the new installation, then stop it.
3. Run `tsstoat backup import backup.age`. Add `--keep-devices` if your other devices still work.

The program asks for the passphrases and does not show them. Never write them in the command.

## 12. Report a message

The team of the instance receives a copy of the message and of its neighbours: up to 15 messages before and 15 after. In an encrypted conversation, the interface first shows the text that the report reveals in clear.

## 13. Notifications

To remove the transparency of the bars and of the windows, clear **Glass effect** in **Settings**, then **General**.

Notifications are off at first. Turn them on in **Settings**, then **General**. A notification says only **New message**. To see the text, check **Show the content in notifications**. Your system can then keep this text outside the vault.

Each channel and each server also has its rules, in its settings: **Notify me about** and **Silence**. At first, you get everything in a conversation, and only the mentions in a server. Stoat keeps these rules and can read them.

## 14. Look after a server

Open **Server settings**. You see only what your permissions allow.

- **Roles**: change a role and its permissions. **Move this role up** and **Move this role down** change the order. A higher role wins over the others.
- **Emojis**: write a name, then click **Choose the image and add**.
- **Audit log**: see who did what on the server.

To delete several messages:

1. Put the mouse on a message. Click **Select**.
2. Check the other messages.
3. Click **Delete the selection**.

Stoat accepts 100 messages at a time, and refuses those older than 7 days.

**Remove all reactions** erases the reactions of a message. **Mark the whole server as read** shows when a channel has an unread message.

## 15. Your Stoat account

- **Settings**, then **Stoat sessions** shows where your account is open. Stoat asks for a proof before it closes a session.
- If the instance changes its terms, a notice shows. Read them, then click **I have read and I accept**. TSStoat accepts nothing for you.
- **Settings**, then **Stoat account** changes your username, your e-mail, your password and the two-step verification. Stoat asks for your password, and for a code if the verification is on.
- After a change of e-mail, Stoat can send a link to the new address. Open it: the old address stays active until then.
- The password of your Stoat account is not the passphrase of your vault. After a change, your other sessions can stay open. Close them in **Stoat sessions** if somebody knows the old password.
- To create an account, recover a forgotten password or delete your account, use the official client.

To turn on the two-step verification:

1. Install an authenticator application on your telephone.
2. In **Stoat account**, click **Turn on the verification**. Give your password.
3. Keep the recovery codes away from this computer. They are the only way in if you lose your telephone, and TSStoat does not save them.
4. Check **I have kept these codes**.
5. Scan the QR code with the application, or copy the key.
6. Type the code that the application shows. Click **Check and turn on**.

## 16. Several accounts

Each profile has its own vault, passphrase and account.

```sh
tsstoat --profile work
```

## 17. Tor and proxy

TSStoat can send all its traffic through Tor or another SOCKS5 proxy. This is off at first.

1. Start Tor. With Tor Browser, keep it open.
2. Set **Connection to Stoat** to **Through Tor**. You find it in the login form, or in **Settings**, then **Network**.
3. Check **IP address and port of the proxy**. The Tor service uses `127.0.0.1:9050`. Tor Browser uses `127.0.0.1:9150`.
4. Click **Log in**, or **Save** in the settings.

In the settings, a change locks the vault. The next unlock uses the new connection. Attached files that are not sent yet are removed.

If the proxy stops, TSStoat stays offline until it comes back. It never connects directly instead.

What Tor does not hide:

- Stoat still knows your account, your contacts and the times when you use it.
- If you used this account without Tor before, Stoat already saw your IP address.
- A link opens in your browser, not in TSStoat. The site can see your IP address. To stay hidden, copy the address into Tor Browser.

Warning: version 0.1.0 does not know this setting. If you go back to it, it connects directly as soon as you unlock the vault, and Stoat sees your IP address. Click **Log out** before you go back.

**Through another SOCKS5 proxy** works in the same way. TSStoat does not support a proxy password.

The search for a new version does not know the setting of the interface. Use:

```sh
tsstoat update check --tor
tsstoat update check --tor=127.0.0.1:9150
```

Without an option, the command asks before it connects directly.

## 18. Problems

| Problem | Solution |
|---|---|
| The connection through the proxy fails | Check that Tor is running and that the port is right (9050 or 9150). Tor can need a minute after its start |
| The browser does not open | Start `tsstoat --no-open`. Open the address that it shows. It works once, for 60 seconds |
| **Open TSStoat from the program** | Press Enter in the terminal, or start TSStoat again |
| Lost passphrase | There is no solution. Delete the folder of the profile, then start again. Your local data is lost, your Stoat account stays |
| The profile is already in use | TSStoat is already open with this profile. Close the other terminal window |

The data is in these folders. A profile is a subfolder `profile-<name>`.

| System | Folder |
|---|---|
| Linux | `~/.local/share/tsstoat` |
| macOS | `~/Library/Application Support/TSStoat` |
| Windows | `%LOCALAPPDATA%\TSStoat` |
