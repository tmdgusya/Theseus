------------------------------ MODULE Connect ------------------------------
(***************************************************************************)
(* How the sovereign connects a model on the bridge (`/models`).           *)
(*                                                                         *)
(* Choose an alias (`deep`, `fast`), then a provider. One that is ready    *)
(* leads straight to its models. Any other asks for a sign-in or a key     *)
(* first, and with the key for the settings the provider also needs.       *)
(*                                                                         *)
(* Signing in and storing a key are jobs in the background. The sovereign  *)
(* may leave while one runs, and its outcome then arrives late: a          *)
(* cancelled sign-in may even have succeeded, because what a provider has  *)
(* granted is stored regardless. Providers also change under the flow:     *)
(* another terminal signs in or out, a token is turned down.               *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Deep, Fast,  \* the aliases the crew's roles ask for
          Providers,   \* each stands for its models: one model per provider is enough here
          Keyed,       \* providers that take a key
          SignsIn,     \* providers with a sign-in
          Needs,       \* keyed providers that also need a setting beside the key
          Nobody,      \* no provider, no model, no alias
          MaxJobs      \* cap on background jobs, for model checking

ASSUME Keyed \cup SignsIn = Providers /\ Needs \subseteq Keyed

VARIABLES
  pc,     \* the screen
  alias,  \* the alias being connected
  prov,   \* the provider chosen for it
  typed,  \* is there something typed on a screen where a secret is typed
  job,    \* the job the screen waits for, 0 for none
  jobs,   \* every job: [kind, prov, st]
  ready,  \* which providers can be called now
  set     \* which model each alias names

flow == <<pc, alias, prov, typed, job>>
vars == <<pc, alias, prov, typed, job, jobs, ready, set>>

Aliases == {Deep, Fast}
JobIds  == 1..MaxJobs
Unused  == [kind |-> "none", prov |-> Nobody, st |-> "unused"]
Ended   == [kind |-> "none", prov |-> Nobody, st |-> "ended"]
Waiting == {"storing", "signin", "asked"}

TypeOK ==
  /\ pc \in {"closed", "aliases", "providers", "ways", "settings", "key", "models"} \cup Waiting
  /\ alias \in Aliases \cup {Nobody} /\ prov \in Providers \cup {Nobody}
  /\ typed \in BOOLEAN /\ job \in 0..MaxJobs
  /\ jobs \in [JobIds -> [kind: {"none", "store", "signin"}, prov: Providers \cup {Nobody},
                          st: {"unused", "running", "cancelled", "ended"}]]
  /\ ready \in [Providers -> BOOLEAN]
  /\ set \in [Aliases -> Providers \cup {Nobody}]

Init ==
  /\ pc = "closed" /\ alias = Nobody /\ prov = Nobody /\ typed = FALSE /\ job = 0
  /\ jobs = [j \in JobIds |-> Unused]
  /\ ready \in [Providers -> BOOLEAN]
  /\ set = [a \in Aliases |-> Nobody]

-----------------------------------------------------------------------------
(* Every move between screens goes through Go, which drops what was typed *)
Go(s, a, p) == pc' = s /\ alias' = a /\ prov' = p /\ typed' = FALSE

Leave == job' = 0 /\ UNCHANGED jobs
CancelJob ==
  /\ job' = 0
  /\ jobs' = IF job = 0 THEN jobs ELSE [jobs EXCEPT ![job].st = "cancelled"]
Start(kind, p) ==
  \E j \in JobIds :
    /\ jobs[j] = Unused /\ \A i \in 1..(j-1) : jobs[i] /= Unused
    /\ jobs' = [jobs EXCEPT ![j] = [kind |-> kind, prov |-> p, st |-> "running"]]
    /\ job' = j

(* Where a provider's own screens begin, and what comes before each *)
TwoWays(p)   == p \in Keyed /\ p \in SignsIn
BeforeWay(p) == IF TwoWays(p) THEN "ways" ELSE "providers"
KeyDoor(p)   == IF p \in Needs THEN "settings" ELSE "key"
At(s, p)     == IF s = "providers" THEN Go(s, alias, Nobody) ELSE Go(s, alias, p)

Open ==
  /\ pc = "closed"
  /\ Go("aliases", Nobody, Nobody) /\ UNCHANGED <<job, jobs, ready, set>>

AliasChosen(a) ==
  /\ pc = "aliases"
  /\ Go("providers", a, Nobody) /\ UNCHANGED <<job, jobs, ready, set>>

(* A ready provider leads to its models, unless the sovereign asks to key it `again` *)
ProviderChosen(p, again) ==
  /\ pc = "providers"
  /\ CASE ready[p] /\ ~again -> Go("models", alias, p) /\ Leave
       [] (~ready[p] \/ again) /\ TwoWays(p) -> Go("ways", alias, p) /\ Leave
       [] (~ready[p] \/ again) /\ p \notin SignsIn -> Go(KeyDoor(p), alias, p) /\ Leave
       [] OTHER -> Go("signin", alias, p) /\ Start("signin", p)
  /\ UNCHANGED <<ready, set>>

WayChosen(way) ==
  /\ pc = "ways"
  /\ IF way = "signin" THEN Go("signin", alias, prov) /\ Start("signin", prov)
                       ELSE Go(KeyDoor(prov), alias, prov) /\ Leave
  /\ UNCHANGED <<ready, set>>

SettingGiven ==
  /\ pc = "settings"
  /\ Go("key", alias, prov) /\ UNCHANGED <<job, jobs, ready, set>>

(* Typing a key, or the answer to a question a sign-in asks, which may be a secret too *)
Typed ==
  /\ pc \in {"key", "asked"} /\ ~typed
  /\ typed' = TRUE /\ UNCHANGED <<pc, alias, prov, job, jobs, ready, set>>

KeyGiven ==
  /\ pc = "key" /\ typed
  /\ Go("storing", alias, prov) /\ Start("store", prov)
  /\ UNCHANGED <<ready, set>>

Answered ==
  /\ pc = "asked"
  /\ Go("signin", alias, prov) /\ UNCHANGED <<job, jobs, ready, set>>

(* The choice of a model sets the alias, if the provider is ready at that moment. The first model *)
(* for `deep` is `fast`'s too while that names none.                                              *)
AliasSet ==
  /\ pc = "models" /\ ready[prov]
  /\ set' = IF alias = Deep /\ set[Deep] = Nobody /\ set[Fast] = Nobody
              THEN [a \in Aliases |-> prov]
              ELSE [set EXCEPT ![alias] = prov]
  /\ Go("closed", Nobody, Nobody) /\ UNCHANGED <<job, jobs, ready>>

AliasRefused ==
  /\ pc = "models" /\ ~ready[prov]
  /\ At("providers", prov) /\ UNCHANGED <<job, jobs, ready, set>>

-----------------------------------------------------------------------------
(* What the background says. A job that was cancelled is heard and changes nothing in the flow *)
Asked(j) ==
  /\ jobs[j].kind = "signin" /\ jobs[j].st \in {"running", "cancelled"}
  /\ IF job = j THEN pc' = "asked" /\ typed' = FALSE ELSE UNCHANGED <<pc, typed>>
  /\ UNCHANGED <<alias, prov, job, jobs, ready, set>>

(* `ok`: a credential was stored, whether or not anyone still waits for it *)
JobEnded(j, ok, failedAt) ==
  /\ jobs[j].st \in {"running", "cancelled"}
  /\ jobs' = [jobs EXCEPT ![j] = Ended]
  /\ ready' = IF ok THEN [ready EXCEPT ![jobs[j].prov] = TRUE] ELSE ready
  /\ IF job = j THEN /\ job' = 0
                     /\ At(IF ok THEN "models" ELSE failedAt, prov)
                ELSE UNCHANGED flow
  /\ UNCHANGED set

KeyStored(j, ok)   == jobs[j].kind = "store" /\ JobEnded(j, ok, "key")
SignInEnded(j, ok) == jobs[j].kind = "signin" /\ JobEnded(j, ok, BeforeWay(prov))

(* Another terminal signs in or out, or a token is turned down *)
StandingChanged(p) ==
  /\ ready' = [ready EXCEPT ![p] = ~ready[p]]
  /\ UNCHANGED <<pc, alias, prov, typed, job, jobs, set>>

-----------------------------------------------------------------------------
(* One screen back. A job the screen waits for is cancelled *)
Back ==
  /\ pc /= "closed"
  /\ CASE pc = "aliases"               -> Go("closed", Nobody, Nobody)
       [] pc = "providers"             -> Go("aliases", Nobody, Nobody)
       [] pc \in {"ways", "models"}    -> At("providers", prov)
       [] pc = "settings"              -> At(BeforeWay(prov), prov)
       [] pc = "key"                   -> At(IF prov \in Needs THEN "settings"
                                               ELSE BeforeWay(prov), prov)
       [] pc = "storing"               -> At("key", prov)
       [] pc \in {"signin", "asked"}   -> At(BeforeWay(prov), prov)
  /\ CancelJob /\ UNCHANGED <<ready, set>>

(* Out of the flow at once *)
Cancel ==
  /\ pc /= "closed"
  /\ Go("closed", Nobody, Nobody) /\ CancelJob /\ UNCHANGED <<ready, set>>

Next ==
  \/ Open \/ SettingGiven \/ Typed \/ KeyGiven \/ Answered \/ AliasSet \/ AliasRefused
  \/ Back \/ Cancel
  \/ \E a \in Aliases : AliasChosen(a)
  \/ \E p \in Providers : StandingChanged(p) \/ \E again \in BOOLEAN : ProviderChosen(p, again)
  \/ \E way \in {"signin", "key"} : WayChosen(way)
  \/ \E j \in JobIds : Asked(j) \/ \E ok \in BOOLEAN : KeyStored(j, ok) \/ SignInEnded(j, ok)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
SigningIn == {j \in JobIds : jobs[j].kind = "signin" /\ jobs[j].st = "running"}

\* From every screen the sovereign can step back, and can leave at once
LeavingIsPossible == pc /= "closed" => ENABLED Back /\ ENABLED Cancel

\* A sign-in runs only while its own screen shows it, so leaving ends it
LeavingEndsSignIn == \A j \in SigningIn : pc \in {"signin", "asked"} /\ job = j

OneSignIn == Cardinality(SigningIn) <= 1

\* A screen that waits, waits for a job that still runs
WaitsForItsJob == pc \in Waiting => job /= 0 /\ jobs[job].st = "running"

\* The outcome of a cancelled job moves no screen and sets no alias
LateChangesNothing ==
  [][\A j \in JobIds :
       (jobs[j].st = "cancelled" /\ jobs'[j].st = "ended") => UNCHANGED <<flow, set>>]_vars

\* An alias changes only when the sovereign picks a model whose provider is ready then: the alias
\* they came for, and with the first `deep` a `fast` that named nothing
AliasByChoice ==
  [][\A a \in Aliases :
       set'[a] /= set[a] =>
         /\ pc = "models" /\ ready[prov] /\ set'[a] = prov
         /\ a = alias \/ (a = Fast /\ alias = Deep /\ set[Deep] = Nobody /\ set[Fast] = Nobody)]_vars

\* What was typed where a secret is typed is gone once that screen is left
SecretDropped == [][pc' /= pc => ~typed']_vars
=============================================================================
