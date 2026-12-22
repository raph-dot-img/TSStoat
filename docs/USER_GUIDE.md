# Guide utilisateur

[English version](#user-guide)

Dans ce guide, un texte en gras est un texte de l'interface.

## 1. Avant de commencer

TSStoat est un client non officiel, sans lien avec Stoat ni avec Signal. Il n'a pas eu d'audit externe.

- Stoat voit toujours qui parle à qui, quand, la taille approchée et les membres des groupes.
- Les salons de serveur et les conversations en clair ne sont pas protégés.
- Un ordinateur compromis, une extension de navigateur malveillante ou un correspondant qui copie tes messages ne sont pas couverts.

Conseil : utilise un profil de navigateur sans extension.

## 2. Premier lancement

1. Lance `tsstoat`. L'interface s'ouvre dans ton navigateur.
2. Lis les limites. Clique sur **J'ai lu ces limites**.
3. Choisis une phrase secrète de 12 caractères au minimum. TSStoat refuse une phrase trop facile à deviner. Le bouton **Proposer une phrase** en crée une bonne.
4. Écris cette phrase dans un endroit sûr. Personne ne peut la retrouver. Si tu la perds, tes données locales sont perdues.
5. Clique sur **Créer le coffre**.
6. Entre ton e-mail et ton mot de passe Stoat. Clique sur **Se connecter**.
7. Si ton compte a la vérification en deux étapes, entre le code.

TSStoat ne crée pas de compte Stoat. Utilise le client officiel pour cela.

Tu peux aussi cliquer sur **Utiliser un jeton de session**. Un jeton donne un accès complet à ton compte : ne le montre à personne.

Garde le programme ouvert dans le terminal. Si tu le fermes, l'interface s'arrête. Appuie sur Entrée dans le terminal pour ouvrir de nouveau l'interface. Appuie sur Ctrl+C pour arrêter.

## 3. Verrouiller

- Clique sur **Verrouiller** quand tu quittes ton ordinateur.
- TSStoat se verrouille aussi seul, après 15 minutes sans activité. Tu peux changer cette durée dans **Réglages**, puis **Général**.

Au verrouillage, le programme efface les clés de sa mémoire, coupe la connexion et vide la page.

## 4. Discuter

- Entrée envoie le message. Maj+Entrée va à la ligne.
- Flèche haut, dans une zone vide, modifie ton dernier message.
- Échap annule une réponse ou une modification.
- Place la souris sur un message pour voir ses actions.
- Au clavier, la touche Tab atteint chaque bouton.

**Rechercher** cherche dans ton historique chiffré et dans les messages en clair déjà chargés. Stoat ne voit pas cette recherche. **Chercher aussi sur l'instance (elle voit ta recherche)** envoie tes mots à Stoat.

TSStoat retire les métadonnées des images avant l'envoi : lieu, date et appareil. Si le format n'est pas géré, un avertissement s'affiche avant l'envoi. Pour les garder, coche **Garder les métadonnées des images (lieu, appareil)**.

TSStoat ne gère pas les appels. Utilise le client officiel.

## 5. Comprendre le badge

Le badge est toujours visible près de la zone de texte. Il parle du **prochain** message.

| Badge | Sens |
|---|---|
| **En clair** | Stoat peut lire le message |
| **Chiffré, non vérifié** | Stoat ne peut pas lire le message, sauf si quelqu'un s'est placé entre vous au premier contact |
| **Chiffré et vérifié** | Le message est chiffré, et vous avez comparé vos numéros de sécurité |

Une conversation chiffrée ne revient jamais seule en clair. Si le chiffrement échoue, le message ne part pas.

## 6. Chiffrer une conversation

Les deux personnes doivent utiliser TSStoat.

1. Ouvre la conversation. Clique sur **Activer le chiffrement**.
2. Attends la réponse de l'autre personne. Avant son accord, la conversation reste en clair.
3. L'autre personne clique sur **Accepter**.
4. Comparez vos numéros de sécurité (section 7).

L'offre expire après 7 jours. Tu peux cliquer sur **Annuler l'offre** avant.

Pour un groupe :

1. Chaque membre clique sur **Activer le chiffrement**. Le groupe reste en clair tant qu'une personne manque. L'interface montre qui manque.
2. Quand tout le monde est prêt, contrôle la liste des membres. Clique sur **Confirmer ces membres**.

Dans un groupe, l'offre expire après 30 jours. Un groupe chiffré ne peut pas revenir en clair. Pour parler en clair, crée un autre groupe.

Pour arrêter dans une conversation à deux, clique sur **Arrêter le chiffrement** dans les réglages de la conversation. L'autre personne doit donner son accord.

Les anciens messages en clair restent lisibles par Stoat. Le chiffrement ne protège que les messages suivants.

## 7. Vérifier un contact

La vérification prouve que personne ne s'est placé entre vous.

1. Clique sur **Numéro de sécurité**.
2. Appelle l'autre personne, ou rencontre-la. N'utilise pas Stoat pour cette étape.
3. Comparez les 60 chiffres. Tu peux aussi importer une image de son QR code avec **Comparer avec une image de QR code**.
4. Si tout est identique, clique sur **Marquer comme vérifié**.

Si les numéros sont différents, ne marque pas ce contact. Quelqu'un peut lire vos messages.

## 8. Quand la clé d'un contact change

TSStoat bloque l'envoi et affiche une alerte. Causes possibles :

- la personne a réinstallé TSStoat ;
- elle a révoqué un appareil volé ;
- quelqu'un intercepte la conversation.

1. Demande à la personne ce qui s'est passé, par un autre moyen que Stoat.
2. Comparez de nouveau vos numéros.
3. Si la personne n'a rien changé, clique sur **Garder l'ancienne clé**.
4. N'utilise **Accepter la nouvelle clé sans la vérifier** que si tu acceptes ce risque.

Dans un groupe, un nouveau membre bloque aussi l'envoi. La liste des membres vient de Stoat, et Stoat peut mentir. Confirme seulement les personnes que tu attends.

Si Stoat montre soudain une autre personne dans une conversation chiffrée, l'envoi est bloqué aussi. Préviens ton contact par un autre moyen.

## 9. Messages illisibles et messages éphémères

- **Message illisible : session inconnue.** Clique sur **Renouveler la session**. TSStoat n'envoie rien avant ton clic. L'autre personne doit ensuite cliquer sur **Accepter**.
- Un message arrivé en clair dans une conversation chiffrée porte une alerte rouge. Ne crois pas son contenu : l'instance peut l'avoir écrit.
- **Messages éphémères** efface les copies locales après la durée choisie. La copie chiffrée reste sur le serveur. Ton correspondant peut aussi garder une copie.

## 10. Appareils

Tu peux avoir 5 appareils. Le nouvel appareil doit être une nouvelle installation, connectée au même compte Stoat, sans conversation chiffrée. Pour l'ajouter :

1. Sur le nouvel appareil, ouvre **Réglages**, puis **Appareils**. Clique sur **Lier cet appareil à un compte existant**. Copie le texte affiché.
2. Sur l'ancien appareil, colle ce texte. Clique sur **Créer le paquet de liaison**.
3. Transporte le fichier toi-même, par exemple avec une clé USB. Ne l'envoie pas par Stoat.
4. Sur le nouvel appareil, importe le fichier.
5. Compare les chiffres des deux appareils. S'ils sont différents, annule.

Pour enlever un appareil que tu n'utilises plus, clique sur **Retirer**. Chaque contact l'apprend avec ton prochain message chiffré. Jusque-là, l'appareil retiré peut encore lire ses nouveaux messages.

Un appareil volé connaît ta clé d'identité. Clique sur **Volé ou perdu** depuis un autre appareil. TSStoat crée alors une nouvelle identité, et tes contacts reçoivent une alerte.

## 11. Sauvegardes

1. Ouvre **Réglages**, puis **Sauvegarde**.
2. Choisis une phrase secrète pour la sauvegarde. Clique sur **Exporter une sauvegarde**.
3. Garde le fichier et la phrase dans deux endroits différents.

La sauvegarde contient tes identités, tes contacts vérifiés, tes réglages et ton historique chiffré. Elle ne contient pas de session. Après une restauration, tes échanges de clés recommencent.

Pour restaurer, utilise une nouvelle installation, connectée au même compte Stoat, sans conversation chiffrée :

1. Clique sur **Fichier de sauvegarde** et choisis le fichier.
2. Écris la phrase secrète de la sauvegarde. Clique sur **Contrôler le fichier**.
3. Contrôle le compte et la date. Clique sur **Restaurer une sauvegarde**.

La restauration retire les appareils de la sauvegarde. Si tes autres appareils marchent encore, coche **Mes autres appareils marchent encore : les garder**.

Tu peux aussi faire ce travail dans un terminal, sans réseau. Arrête d'abord TSStoat.

1. Pour exporter, lance `tsstoat backup export sauvegarde.age`.
2. Pour restaurer, connecte-toi une fois avec la nouvelle installation, puis arrête-la.
3. Lance `tsstoat backup import sauvegarde.age`. Ajoute `--keep-devices` si tes autres appareils marchent encore.

Le programme demande les phrases secrètes et ne les affiche pas. Ne les écris jamais dans la commande.

## 12. Signaler un message

L'équipe de l'instance reçoit une copie du message et de ses voisins : jusqu'à 15 messages avant et 15 après. Dans une conversation chiffrée, l'interface montre d'abord le texte que le signalement révèle en clair.

## 13. Notifications

Les notifications sont désactivées au départ. Active-les dans **Réglages**, puis **Général**. Une notification dit seulement **Nouveau message**. Pour voir le texte, coche **Montrer le contenu dans les notifications**. Ton système peut alors garder ce texte hors du coffre.

Chaque salon et chaque serveur a aussi ses règles, dans ses réglages : **Me prévenir pour** et **Silence**. Au départ, tu reçois tout dans une conversation, et seulement les mentions dans un serveur. Stoat garde ces règles et peut les lire.

## 14. S'occuper d'un serveur

Ouvre **Réglages du serveur**. Tu vois seulement ce que tes permissions autorisent.

- **Rôles** : change un rôle et ses permissions. **Monter ce rôle** et **Descendre ce rôle** changent l'ordre. Un rôle plus haut l'emporte sur les autres.
- **Émojis** : écris un nom, puis clique sur **Choisir l'image et ajouter**.
- **Journal** : regarde qui a fait quoi sur le serveur.

Pour supprimer plusieurs messages :

1. Place la souris sur un message. Clique sur **Sélectionner**.
2. Coche les autres messages.
3. Clique sur **Supprimer la sélection**.

Stoat accepte 100 messages à la fois, et refuse ceux de plus de 7 jours.

**Retirer toutes les réactions** efface les réactions d'un message. **Marquer tout le serveur comme lu** apparaît quand un salon a un message non lu.

## 15. Ton compte Stoat

- **Réglages**, puis **Sessions Stoat** montre où ton compte est ouvert. Stoat demande une preuve avant de fermer une session.
- Si l'instance change ses conditions, un avis s'affiche. Lis-les, puis clique sur **J'ai lu et j'accepte**. TSStoat n'accepte rien à ta place.
- Pour changer ton e-mail, ton mot de passe, ton nom d'utilisateur ou la vérification en deux étapes, utilise le client officiel.

## 16. Plusieurs comptes

Chaque profil a son coffre, sa phrase secrète et son compte.

```sh
tsstoat --profile travail
```

## 17. Problèmes

| Problème | Solution |
|---|---|
| Le navigateur ne s'ouvre pas | Lance `tsstoat --no-open`. Ouvre l'adresse affichée. Elle marche une seule fois, pendant 60 secondes |
| **Ouvre TSStoat depuis le programme** | Appuie sur Entrée dans le terminal, ou relance TSStoat |
| Phrase secrète oubliée | Il n'y a pas de solution. Supprime le dossier du profil, puis recommence. Tes données locales sont perdues, ton compte Stoat reste |
| Le profil est déjà utilisé | TSStoat est déjà ouvert avec ce profil. Ferme l'autre fenêtre du terminal |

Les données sont dans ces dossiers. Un profil est un sous-dossier `profile-<nom>`.

| Système | Dossier |
|---|---|
| Linux | `~/.local/share/tsstoat` |
| macOS | `~/Library/Application Support/TSStoat` |
| Windows | `%LOCALAPPDATA%\TSStoat` |

---

# User guide

[Version française](#guide-utilisateur)

In this guide, a text in bold is a text of the interface.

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
6. Enter your Stoat e-mail and password. Click **Log in**.
7. If your account has two-step verification, enter the code.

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

An encrypted conversation never goes back to clear by itself. If the encryption fails, the message is not sent.

## 6. Encrypt a conversation

Both people must use TSStoat.

1. Open the conversation. Click **Enable encryption**.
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

1. Click **Safety number**.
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
- To change your e-mail, your password, your username or the two-step verification, use the official client.

## 16. Several accounts

Each profile has its own vault, passphrase and account.

```sh
tsstoat --profile work
```

## 17. Problems

| Problem | Solution |
|---|---|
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
