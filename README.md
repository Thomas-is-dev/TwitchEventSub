# Twitch EventSub en Rust

**Français** | [English](README.en.md)

Base Rust pour recevoir les notifications Twitch via EventSub WebSocket.
L'ancien Twitch PubSub a été arrêté : ce projet utilise son successeur officiel,
EventSub.

## Langue

L'application choisit automatiquement la première langue système prise en charge :
français (`fr`) ou anglais (`en`). Si aucune langue disponible n'est reconnue,
l'anglais est utilisé. Les données JSON et les erreurs fournies directement par
Twitch ou par les bibliothèques externes restent dans leur langue d'origine.
Chaque message de la console commence par la date et l'heure locales :
`[JJ/MM/AAAA HH:MM:SS]` en français ou `[MM/JJ/AAAA HH:MM:SS]` en anglais.
Pour conserver ce préfixe dans vos propres handlers, utilisez `console_out!`
au lieu de `println!`, et `console_err!` au lieu de `eprintln!`.

Les traductions sont regroupées dans `src/i18n/en.rs` et `src/i18n/fr.rs`.
Pour ajouter une langue, créez son catalogue avec les mêmes clés et arguments,
puis ajoutez sa détection et son branchement dans `src/i18n.rs`. Les clés et les
formats utilisés par le code sont vérifiés à la compilation.

## Prérequis

- Rust 1.88 ou plus récent (édition 2024)
- Une application Twitch enregistrée
- Un User Access Token adapté aux événements souscrits
- Les scopes OAuth requis par chaque type d'événement

## Configuration

1. Copiez `.env.example` vers `.env`.
2. Renseignez `TWITCH_CLIENT_ID` et `TWITCH_ACCESS_TOKEN` comme expliqué ci-dessous.
3. Utilisez un **User Access Token** obtenu avec cette application, sans préfixe
   `Bearer` ou `OAuth`. Un App Access Token ne fonctionne pas avec EventSub WebSocket.
4. Copiez `channels.example.json` vers `channels.json`, puis remplacez les
   exemples par les logins Twitch et les événements à suivre. `channels.json`
   est ignoré par Git : vos préférences locales ne seront pas publiées.
   Redémarrez après modification.

### Obtenir un User Access Token

Le **Client Secret n'est pas le token**.
Ne le mettez pas dans `TWITCH_ACCESS_TOKEN`. La méthode suivante convient à un
test local ; pour une application pérenne, Twitch recommande le flux OAuth avec
[PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/#pkce-enhanced-authorization-code-grant-flow).

1. Ouvrez la [console développeur Twitch](https://dev.twitch.tv/console/apps),
   puis **Manage** sur votre application. Copiez son **Client ID**.
2. Dans **OAuth Redirect URLs**, ajoutez exactement `http://localhost:3000`,
   cliquez sur **Add**, puis enregistrez l'application.
3. Dans PowerShell, remplacez `VOTRE_CLIENT_ID` par le Client ID de cette
   application et exécutez ces lignes. Elles génèrent une adresse Twitch et
   une valeur `state` aléatoire ; elles ne demandent pas le Client Secret.

   ```powershell
   $clientId = "VOTRE_CLIENT_ID"
   $bytes = New-Object byte[] 16
   $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
   try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
   $state = [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
   "https://id.twitch.tv/oauth2/authorize?response_type=token&client_id=$clientId&redirect_uri=http%3A%2F%2Flocalhost%3A3000&scope=&state=$state"
   ```

4. Ouvrez l'adresse affichée dans le navigateur, connectez-vous au compte Twitch
   souhaité et autorisez l'application. La page `localhost` peut afficher une
   erreur de connexion : regardez alors la barre d'adresse du navigateur.
5. Vérifiez que la valeur après `state=` correspond à `$state` dans PowerShell
   (`$state` affiche sa valeur). Si elle diffère, n'utilisez pas le token.
   Copiez uniquement la valeur après `access_token=` et avant le prochain `&` ;
   ne copiez ni l'adresse complète ni le Client Secret.
6. Dans `.env`, renseignez ces deux lignes avec les valeurs obtenues :

   ```dotenv
   TWITCH_CLIENT_ID=VOTRE_CLIENT_ID
   TWITCH_ACCESS_TOKEN=VOTRE_USER_ACCESS_TOKEN
   ```

   N'ajoutez pas de préfixe `Bearer` ou `oauth:`. Le Client Secret n'a pas besoin
   d'être présent dans `.env`. Ne partagez jamais le token, le secret ou l'adresse
   complète de redirection.
7. Lancez `cargo run -- --check-auth` : `[AUTH OK]` confirme la validation, puis
   lancez `cargo run`.

Cette adresse demande un token sans scope, suffisant pour `stream.online` et
`stream.offline`. Pour les abonnements payants du broadcaster connecté, remplacez
`scope=` dans l'adresse par `scope=channel%3Aread%3Asubscriptions` avant de
l'ouvrir. D'autres événements nécessitent d'autres scopes et identités.

### Renouvellement automatique

Facultativement, ajoutez à `.env` le refresh token obtenu avec votre User Access
Token :

```dotenv
TWITCH_REFRESH_TOKEN=VOTRE_REFRESH_TOKEN
TWITCH_CLIENT_SECRET=VOTRE_CLIENT_SECRET
```

Le Client Secret est nécessaire si votre application Twitch est de type
**confidentiel** ; omettez cette ligne pour un client public. Le refresh token,
l'access token et le Client ID doivent provenir de la même autorisation et de la
même application. Le flux implicite décrit ci-dessus **ne fournit pas de refresh
token** : utilisez un flux Twitch autorisant le renouvellement, comme
[Authorization Code ou PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/).

Si Twitch refuse l'access token lors de sa validation, le programme tente de le
renouveler ; en cours d'exécution il reconnecte ensuite EventSub. Sous Windows,
les tokens renouvelés sont sauvegardés dans le Gestionnaire d'identifiants Windows
(service `twitch-events`, compte correspondant au Client ID). Si un ancien fichier
`.twitch-tokens.json` correspond à l'autorisation, il est copié dans le gestionnaire,
puis supprimé après confirmation de l'enregistrement. Si sa suppression échoue,
l'application affiche une erreur ; supprimez alors le fichier manuellement.

Sur les autres systèmes, les tokens renouvelés restent sauvegardés en clair dans
`.twitch-tokens.json`. Le fichier `.env` contient également des secrets en clair
sur tous les systèmes : protégez leurs permissions et ne les partagez pas. Ces
fichiers sont ignorés par Git. Ne lancez qu'une instance à la fois. Une modification
du refresh token configuré permet de repartir d'une nouvelle autorisation. En cas
d'échec du renouvellement, vérifiez les identifiants ou réautorisez l'application.

#### Alternative : Twitch Token Generator

[Twitch Token Generator](https://twitchtokengenerator.com/) est un service tiers,
non officiel : utilisez-le uniquement si vous lui faites confiance. Il reçoit
les tokens générés et les autorisations que vous accordez. Privilégiez la méthode
officielle ci-dessus pour votre propre application.

Pour un essai, choisissez **Custom Scope Token**, sélectionnez uniquement les
scopes nécessaires et autorisez le compte Twitch concerné. Sans configuration
personnalisée, le site utilise son application partagée : copiez **à la fois**
l'`Access token` et le `Client ID` affichés par le site respectivement dans
`TWITCH_ACCESS_TOKEN` et `TWITCH_CLIENT_ID` de `.env`. Ne mélangez pas ce token
avec le Client ID d'une autre application.

Ne renseignez pas votre Client Secret sur ce site. Son application partagée est
destinée aux essais, pas à la production. Testez ensuite avec
`cargo run -- --check-auth`. Son refresh token ne peut pas être renouvelé par ce
programme sans les identifiants de cette application ; utilisez votre propre
application pour le renouvellement automatique.

### Choisir les chaînes

```json
{
  "ignored_users": ["nightbot", "moobot", "wizebot", "streamelements"],
  "channels": [
    {"username": "premiere_chaine", "events": ["stream.online", "stream.offline"]},
    {"username": "autre_chaine", "events": ["stream.online", "channel.raid"]}
  ]
}
```

`ignored_users` contient les logins dont les messages sont masqués dans tous les
chats, sans distinction de casse. Modifiez la liste ou utilisez `[]` pour ne
filtrer personne. Si elle est absente, aucun utilisateur n'est ignoré. L'ancien
format en tableau reste accepté, mais ne filtre aucun utilisateur : utilisez le
format ci-dessus pour activer le filtre. Redémarrez après modification.

Le programme recherche automatiquement l'ID Twitch de chaque login. Il signale les
logins inconnus et les événements non reconnus. Si un login est introuvable ou
rejeté comme invalide, les chaînes valides continuent d'être suivies, mais la
fenêtre de chat ne s'ouvre pas : leurs messages de chat ne sont alors pas visibles.
Corrigez `channels.json` et redémarrez pour réafficher la fenêtre. Si aucune
chaîne n'est valide, le programme reste en attente ; utilisez `Ctrl+C` pour
l'arrêter. L'ancienne variable
`TWITCH_BROADCASTER_ID` n'est plus utilisée ; vous pouvez la retirer de `.env`.
`channel.raid` suit les raids **vers** la chaîne configurée.

#### Sélection et autorisations des événements

```json
{
  "ignored_users": ["nightbot", "moobot", "wizebot", "streamelements"],
  "channels": [
    {"username": "autre_chaine", "events": "public",
     "exclude_events": ["channel.chat.message"]},
    {"username": "ma_chaine", "events": ["all"],
     "exclude_events": ["channel.chat.message", "channel.follow"]}
  ]
}
```

`events` accepte une liste de noms ou d'objets personnalisés, ou un sélecteur
seul. Dans une liste, les sélecteurs peuvent être combinés avec des noms et des
objets. Les abonnements strictement identiques ne sont créés qu'une fois.
`exclude_events` est facultatif : il exclut tous les abonnements de chaque type
nommé, y compris les objets personnalisés. Les noms exclus inconnus sont refusés.

- `all` : tous les types du catalogue de chaîne intégré, publics et privés.
- `public` : événements sans autorisation du broadcaster **et** événements de
  chat accessibles au compte du lecteur.
- `chat` : uniquement ces événements de chat.
- `private` : événements qui nécessitent les droits du broadcaster ou d'un
  modérateur de la chaîne.

Cette classification décrit l'accès EventSub, pas nécessairement la visibilité
des informations sur le site Twitch. Les événements publics sans scope sont
`stream.online`, `stream.offline`, `channel.update`, `channel.raid` et
`channel.shared_chat.begin`, `.update`, `.end` (préfixe complet
`channel.shared_chat` pour chacun). Les événements `chat` nécessitent
`user:read:chat` sur le token du lecteur ; celui-ci doit pouvoir rejoindre le
chat. Les notifications `channel.chat.user_message_hold` et `.user_message_update`
concernent les messages du compte connecté, pas tous les messages retenus.

Les événements privés incluent les abonnements, Bits, points, sondages, prédictions,
objectifs, Hype Train, campagnes caritatives, publicités et actions de modération.
Ils demandent des scopes propres à chaque type et, selon le cas, le token du
broadcaster ou celui d'un modérateur autorisé. Par exemple, `channel.follow`
exige `moderator:read:followers` et le rôle de broadcaster ou modérateur ;
`channel.subscribe` exige `channel:read:subscriptions` et le token du broadcaster.
Être modérateur ne donne pas accès à tous les événements privés. Les événements
Guest Star en bêta peuvent demander un rôle de modérateur Guest Star distinct.

`all` essaie les abonnements du catalogue, il ne contourne pas les permissions :
les refus Twitch sont affichés individuellement et les autres restent actifs.
Les limites Twitch (abonnements et accès au chat) s'appliquent. Le catalogue
versionné dans `src/event_catalog.rs` couvre les types de chaîne WebSocket
répertoriés dans la documentation Twitch, une version par type ; les événements
liés à une application, à un utilisateur ou à un autre transport ne sont pas
inclus automatiquement. Les nouveaux types Twitch ne sont pas ajoutés
automatiquement. Un objet personnalisé permet de choisir une autre version ou
condition, sans contourner les restrictions Twitch. Consultez la
[référence EventSub](https://dev.twitch.tv/docs/eventsub/reference/) pour les
scopes, conditions, versions et restrictions exacts de chaque type.

Les messages techniques `keepalive` sont masqués par défaut. Pour les afficher,
ajoutez `TWITCH_SHOW_KEEPALIVE=true` dans `.env` ; utilisez `false` pour les masquer
à nouveau, puis redémarrez. Cette option ne modifie pas les notifications :
`stream.online` et `stream.offline` signalent les changements d'état reçus.
Le programme affiche séparément un instantané de l'état des chaînes au démarrage
et après reconnexion ; cet instantané n'est pas envoyé aux handlers. Une erreur
API est signalée sans considérer les chaînes comme hors ligne.

### Reconnexion

Le programme répond aux pings WebSocket, y compris avant le message de bienvenue.
En cas de fermeture, d'erreur WebSocket ou d'absence prolongée de notifications
et de keepalive, le programme se reconnecte et recrée les abonnements configurés.
Les tentatives sont espacées progressivement de 1 à 60 secondes. Les événements
manqués pendant une interruption ne sont pas rejoués par Twitch.

Lors d'une demande de migration `session_reconnect`, l'ancienne connexion reste
active jusqu'au message de bienvenue de la nouvelle ; Twitch transfère alors les
abonnements sans qu'il soit nécessaire de les recréer. Si la migration échoue,
le programme ouvre une nouvelle session et recrée les abonnements.
Les échecs réseau temporaires ou erreurs HTTP 429/5xx pendant la création des
abonnements déclenchent une nouvelle tentative individuelle après 30 secondes,
sans interrompre les abonnements déjà actifs tant que la session reste ouverte.
Les révocations sont signalées ; les erreurs
d'autorisation restent signalées et nécessitent une correction manuelle. Si la
validation du token ou la recherche des chaînes échoue au démarrage, relancez
le programme après correction ; la reconnexion concerne la session EventSub.

### Autorisations et erreurs 401

Oui, il est possible de suivre des événements publics de plusieurs chaînes.
`stream.online` et `stream.offline` ne demandent aucun scope ni autorisation du
broadcaster ; il faut néanmoins un User Access Token valide pour le transport WebSocket.
Pour ces événements, le token peut appartenir à un autre compte que le broadcaster.

En revanche, tous les événements ne sont pas publics. Pour `channel.subscribe`,
`channel.subscription.gift` et `channel.subscription.message`, Twitch exige
`channel:read:subscriptions` **et** un token du broadcaster concerné. Un token
personnel valide ne donne donc pas accès aux subs payants d'autres chaînes.
`channel.follow` demande notamment `moderator:read:followers` et un compte
broadcaster ou modérateur de la chaîne. Les événements de chat exigent notamment
`user:read:chat` ; les autres événements ont leurs propres conditions et scopes.
Ajouter un scope nécessite de réautoriser l'application et d'obtenir un nouveau token.

Au démarrage puis toutes les heures, le token est validé auprès de Twitch : son
Client ID doit correspondre à `TWITCH_CLIENT_ID`. Une erreur 401 sur un événement
peut également indiquer un scope manquant ou une identité non autorisée ; consultez
le message affiché et les conditions du type concerné dans la documentation Twitch.
Les autres événements restent actifs si une partie seulement des abonnements échoue.
Pour le chat, l'identité utilisée est celle du token, pas nécessairement celle du
broadcaster.

### Tester l'authentification

```bash
cargo run -- --check-auth
```

Cette commande valide le token auprès de Twitch, vérifie qu'il appartient au
Client ID configuré et qu'il s'agit d'un token utilisateur. Elle ne crée aucun
abonnement et ne nécessite pas `channels.json`. Elle affiche `[AUTH OK]` en cas
de succès, sans afficher le token. Si un refresh token est configuré, elle peut
renouveler et sauvegarder les tokens lorsque la validation renvoie HTTP 401.

- **HTTP 401 à la validation** : Twitch a refusé le token chargé. Vérifiez la
  valeur de `TWITCH_ACCESS_TOKEN`, puis obtenez si nécessaire un nouveau User
  Access Token depuis l'application correspondant à `TWITCH_CLIENT_ID`.
- **Client ID différent** : le token a été obtenu pour une autre application.
- **App Access Token** : EventSub WebSocket exige un User Access Token.
- **HTTP 401/403 pour un événement après `[ABONNÉ]` / `[SUBSCRIBED]` ou la connexion** :
  vérifiez ses scopes et l'identité requise ; les événements publics peuvent
  continuer à fonctionner.

Les variables déjà définies dans l'environnement ont priorité sur `.env` ;
vérifiez notamment qu'un ancien `TWITCH_ACCESS_TOKEN` n'y est pas défini. Ne
partagez ni token ni URL de redirection OAuth. Voir la
[documentation Twitch sur les tokens](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/).

## Lancement

```bash
cargo run
```

Une fenêtre de lecture du chat s'ouvre en plus de la console. Configurez
`channel.chat.message` pour les chaînes souhaitées et donnez au token le scope
`user:read:chat`. Le filtre `ignored_users` de `channels.json`
s'applique à la fenêtre. Les messages du chat sont affichés uniquement dans
la fenêtre, avec les badges Twitch et la couleur du pseudo. Les badges globaux et
propres à chaque chaîne sont chargés via l'API Twitch ; leur nom apparaît pendant
le chargement ou s'ils sont indisponibles. Les boutons `-` et `+`
et la valeur modifiable en bas ajustent la taille du texte (20 px par défaut) et
des emotes (24 × 24 px maximum à cette taille) pour la session. La taille de
base des emotes se règle avec `DEFAULT_EMOTE_SIZE` dans `src/gui.rs`. La case en bas
affiche ou masque l'heure locale de réception des messages. La flèche en bas
permet de revenir aux derniers messages. Fermer la fenêtre arrête
le programme ;
`cargo run -- --check-auth` reste utilisable sans fenêtre.

Pour démarrer sans interface, utilisez `cargo run -- --nogui`. Les autres
événements restent affichés dans la console, mais les messages du chat ne sont
pas affichés. Utilisez `Ctrl+C` pour arrêter le programme.

Les emotes Twitch, BetterTTV et 7TV sont affichées en images lorsque disponibles.
Les emotes animées sont actuellement affichées sous forme d'image fixe. Les noms
restent visibles pendant le chargement ou en cas d'erreur ; les erreurs sont
signalées dans la fenêtre et la console. La fenêtre conserve les 500 derniers
messages et jusqu'à 512 images. À la limite du cache, les nouvelles emotes et les nouveaux badges
restent en texte jusqu'au redémarrage.

Pour charger les emotes BetterTTV et 7TV, le programme contacte ces services et
leurs CDN avec l'ID public des chaînes suivies ; le token Twitch et les messages
ne leur sont pas transmis. Les emotes Twitch utilisent le CDN de Twitch.

## Contenu du dépôt

Voici les fichiers maintenus du dépôt ; `.env`, `channels.json` et `target/`
sont locaux ou générés et ne figurent pas dans cet inventaire.

```text
.
├── .github/
│   ├── dependabot.yml
│   └── workflows/ci.yml
├── .env.example
├── .gitignore
├── Cargo.lock
├── Cargo.toml
├── LICENSE
├── README.md
├── README.en.md
├── channels.example.json
├── src/
│   ├── auth.rs
│   ├── config.rs
│   ├── console.rs
│   ├── event_catalog.rs
│   ├── events.rs
│   ├── eventsub.rs
│   ├── gui.rs
│   ├── gui/
│   │   └── assets.rs
│   ├── handlers.rs
│   ├── i18n.rs
│   ├── i18n/
│   │   ├── en.rs
│   │   └── fr.rs
│   ├── main.rs
│   ├── streams.rs
│   └── subscriptions.rs
└── tests/unit/
    ├── auth.rs
    ├── config.rs
    ├── console.rs
    ├── eventsub.rs
    ├── gui.rs
    ├── handlers.rs
    ├── i18n.rs
    ├── startup.rs
    ├── streams.rs
    └── subscriptions.rs
```

Les noms prédéfinis, leurs versions et leur catégorie figurent dans
`src/event_catalog.rs`.

Pour un autre type, indiquez explicitement sa version et sa condition dans `events` :

```json
{
  "username": "ma_chaine",
  "events": [
    {
      "type": "channel.follow",
      "version": "2",
      "condition": {
        "broadcaster_user_id": "$broadcaster_id",
        "moderator_user_id": "$user_id"
      }
    }
  ]
}
```

`$broadcaster_id` représente l'ID du login configuré et `$user_id` celui du token.
Pour agir sur un événement, ajoutez une branche dans `handle` dans `src/handlers.rs`
et retournez `true`. Sans branche personnalisée, les événements reçus restent
affichés en JSON par `src/events.rs`. Les événements online/offline signalent un
changement ; l'instantané initial est affiché séparément.

## Important : état du projet

Ce dépôt est un socle de démarrage, pas une implémentation exhaustive certifiée de
tous les événements Twitch. Les conditions, versions et scopes sont spécifiques à
chaque événement. Certains événements demandent une configuration/identité différente
(par exemple modérateur, broadcaster ou utilisateur de chat).

Le client affiche les événements reçus en JSON afin de ne perdre aucun champ.
Il ne gère pas encore la pagination/synchronisation des subscriptions.

Documentation officielle :
- https://dev.twitch.tv/docs/eventsub/
- https://dev.twitch.tv/docs/eventsub/eventsub-subscription-types/
- https://dev.twitch.tv/docs/authentication/

## Vérifications développeur

La CI vérifie aussi la compatibilité avec Rust 1.88. Pour lancer localement les
mêmes contrôles que sur la branche stable :

```bash
cargo fmt --all -- --check
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

Dependabot vérifie chaque semaine les mises à jour Cargo et GitHub Actions.

## Licence

Ce projet est distribué sous licence MIT. Voir [LICENSE](LICENSE).
