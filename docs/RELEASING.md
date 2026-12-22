# Publier une version

La CI construit une release en brouillon. Elle ne signe rien et ne publie rien. La clé secrète reste sur ta machine, hors ligne. Elle ne va jamais dans le dépôt, dans les secrets de GitHub ou dans une commande de ce projet.

## Avant la première release

1. Rends le dépôt public. Dans un dépôt privé, `tsstoat update check` ne trouve rien. L'attestation de provenance peut aussi échouer.
2. Dans les réglages du dépôt, protège les étiquettes `v*` : toi seul peux les créer, personne ne peut les déplacer.
3. Active les releases immuables, si GitHub les propose pour ton dépôt. Une release publiée ne change alors plus.
4. Dans les réglages de sécurité du dépôt, active le signalement privé des failles (« Private vulnerability reporting »). `SECURITY.md` envoie les gens vers ce formulaire.
5. Si l'adresse du dépôt change, change `RELEASES` dans `crates/tsstoat/src/update.rs`. C'est la seule copie de l'adresse dans le code.
6. Installe `minisign` 2.0 ou plus récent. Les versions 0.12 et antérieures ne connaissent pas ta clé.

## Préparer la version

1. Compare le client avec l'API de Stoat en ligne : `docs/research/stoat.md`, section 1.
2. Change `version` dans `[workspace.package]` du fichier `Cargo.toml`. Lance `cargo check` pour mettre `Cargo.lock` à jour.
3. Lance `cargo xtask verify`. La dernière ligne doit être `TSSTOAT VERIFY: PASS`.
4. Fais le commit, puis crée et pousse l'étiquette. Exemple pour la version 1.2.3 :

   ```sh
   version=1.2.3
   git tag -a "v$version" -m "TSStoat $version"
   git push origin main "v$version"
   ```

5. Attends la fin du workflow « Release ». Il crée un brouillon avec 10 fichiers :
   - 5 programmes, `tsstoat-1.2.3-<cible>` ;
   - les licences des dépendances, `tsstoat-1.2.3-licenses.txt`, et celles de la bibliothèque standard de Rust, `tsstoat-1.2.3-licenses-rust.html` ;
   - 2 listes de composants (SBOM), pour le programme et pour l'interface ;
   - `SHA512SUMS`.

## Contrôler

Ta signature dit : « ces fichiers viennent de mon code ». Contrôle donc les fichiers avant de signer.

1. Télécharge tout le brouillon dans un dossier vide :

   ```sh
   mkdir "release-$version" && cd "release-$version"
   gh release download "v$version" --repo raph-dot-img/TTStoat
   ```

2. Contrôle les fichiers. `sha512sum` doit afficher 9 fois `OK`. Sur macOS, utilise `shasum -a 512 -c` :

   ```sh
   wc -l SHA512SUMS
   sha512sum --check SHA512SUMS
   ```

3. Contrôle la provenance. Chaque fichier doit venir de ce workflow et de cette étiquette :

   ```sh
   for file in tsstoat-*; do
     gh attestation verify "$file" --repo raph-dot-img/TTStoat \
       --signer-workflow raph-dot-img/TTStoat/.github/workflows/release.yml \
       --source-ref "refs/tags/v$version" || break
   done
   ```

4. Contrôle que l'étiquette pointe sur ton commit : `git ls-remote origin "refs/tags/v$version^{}"` et `git rev-parse "v$version^{commit}"` doivent donner la même valeur.
5. Construis toi-même le programme pour Linux, puis compare les empreintes : `docs/BUILDING.md`, « Refaire le programme d'une release ». C'est le seul contrôle qui ne fait pas confiance à GitHub.
6. Lance le programme de ta machine et fais un essai rapide.

En cas de différence, ne signe pas. Supprime le brouillon et cherche la cause.

## Signer

1. Copie `SHA512SUMS` sur la machine qui a la clé secrète.
2. Lis le fichier. Il doit avoir 9 lignes, toutes avec la bonne version.
3. Signe. Le commentaire de confiance est obligatoire, car la même clé signe tes autres logiciels :

   ```sh
   version=1.2.3
   minisign -S -m SHA512SUMS -t "product=TSStoat version=$version"
   ```

   `minisign` demande le mot de passe et écrit `SHA512SUMS.minisig2`. Si ta clé n'est pas dans `~/.minisign/minisign2.key`, ajoute `-s <fichier>`.
4. Copie `SHA512SUMS.minisig2` dans le dossier de la release.
5. Contrôle la signature avec deux programmes différents :

   ```sh
   minisign -V -m SHA512SUMS -p <dépôt>/keys/release.minisign2.pub
   <dépôt>/target/dist/tsstoat-<version>-<cible> verify-release SHA512SUMS
   ```

   La deuxième commande vient de ta propre construction. Elle contrôle la signature, le produit, la version et les 9 fichiers.

## Publier

1. Ajoute la signature au brouillon :

   ```sh
   gh release upload "v$version" SHA512SUMS.minisig2 --repo raph-dot-img/TTStoat
   ```

2. Écris les notes de version sur la page du brouillon. Dis clairement les limites connues.
3. Publie le brouillon comme dernière version. `tsstoat update check` lit seulement la « dernière version » de GitHub.
4. Avec l'ancienne version du programme, lance `tsstoat update check`. Elle doit trouver la nouvelle.

N'enlève jamais la signature d'une version publiée et ne remplace jamais ses fichiers. Pour corriger une erreur, publie une version avec un numéro plus grand. Le programme refuse un numéro plus petit.

## Ce que la mise à jour ne détecte pas

Une personne qui contrôle la page de GitHub ne peut pas faire accepter un faux programme. Elle peut par contre cacher une nouvelle version : le programme répond alors « tu as la dernière version ». Annonce donc aussi les corrections de sécurité ailleurs, par exemple sur ton site.

## Remplacer la clé de release

Le programme contient la clé publique. Il ne la télécharge jamais. Une ancienne version refuse donc tout ce que la nouvelle clé signe : chaque personne doit installer une fois la nouvelle version à la main.

### Clé perdue, mais pas volée

Les versions déjà publiées restent sûres.

1. Crée une nouvelle paire hors ligne : `minisign -G`. Garde une copie de secours chiffrée, dans un autre lieu.
2. Remplace la clé publique sur ton site. Écris la date et la raison.
3. Fais les changements dans le dépôt :
   - `keys/release.minisign2.pub` ;
   - la clé et son identifiant dans `SPEC.md`, section 11.
4. Lance `cargo xtask verify`, puis publie une nouvelle version avec la procédure de ce document.
5. Dans les notes de version, dis que `update check` va refuser cette version. Explique l'installation à la main. Donne la nouvelle clé et le lien vers ton site.

### Clé volée, ou doute

Un voleur peut signer un faux TSStoat, et de faux exemplaires de tes autres logiciels. Il doit encore faire arriver le fichier chez les gens, par exemple avec ton compte GitHub. Agis vite et dans cet ordre :

1. Sécurise ton compte GitHub : change le mot de passe, ferme les sessions, supprime les jetons, contrôle les clés SSH et la double authentification.
2. Contrôle la dernière release et les étiquettes. Compare avec tes copies locales. Supprime ce qui ne vient pas de toi.
3. Annonce le vol sur ton site et sur la page du dépôt. Donne l'identifiant de l'ancienne clé et la date de la dernière signature sûre. Demande aux gens de ne plus utiliser `update check` avec les anciennes versions.
4. Retire l'ancienne clé de ton site. Garde son identifiant dans l'annonce.
5. Fais les étapes de « Clé perdue ». Signe aussi de nouveau tes autres logiciels.

Minisign n'a pas de liste de révocation. Les anciennes versions vont donc toujours accepter l'ancienne clé. Seule l'annonce protège les gens qui les utilisent.
