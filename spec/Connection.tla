---------------------------- MODULE Connection ----------------------------
(***************************************************************************)
(* How a request gets its credential, for one provider.                    *)
(*                                                                         *)
(* Several crews, in several processes, share one stored credential. An    *)
(* OAuth credential goes stale and is refreshed at the provider, and the   *)
(* provider rotates it: the refresh token that was used stops working. So  *)
(* two refreshes at once, or a rotated token that is never stored, sign    *)
(* the sovereign out. Every write of the store happens under a lock, and a *)
(* crew that gets the lock looks again before it refreshes.                *)
(*                                                                         *)
(* A stored credential owns the provider. The environment is read only     *)
(* when nothing is stored, never as a fallback after a failed refresh:     *)
(* that would bill another account without saying so.                      *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Crews,    \* requests that may run at once, in any process
          Nobody,   \* the lock's holder when it is free
          MaxGen    \* cap on issued tokens, for model checking

VARIABLES
  cred,      \* the store: [kind, gen, fresh]
  ambient,   \* does the environment hold a key
  valid,     \* the token generation the provider still accepts for a refresh
  issued,    \* the newest generation the provider issued
  lock,      \* who may write the store
  pc,        \* where each crew's request stands
  got,       \* the rotated token a crew holds and has not stored yet
  using,     \* what a request goes out with: [source, gen]
  signedIn,  \* what the sovereign last asked for (for observation)
  lost       \* a rotated token was lost to a crash or a dropped reply (for observation)

vars == <<cred, ambient, valid, issued, lock, pc, got, using, signedIn, lost>>

None    == [kind |-> "none", gen |-> 0, fresh |-> FALSE]
Unsent  == [source |-> "none", gen |-> 0]
Holding == {"holding", "exchanging", "persisting"}

TypeOK ==
  /\ cred \in [kind: {"none", "key", "oauth"}, gen: 0..MaxGen, fresh: BOOLEAN]
  /\ ambient \in BOOLEAN /\ signedIn \in BOOLEAN /\ lost \in BOOLEAN
  /\ valid \in 0..MaxGen /\ issued \in 0..MaxGen
  /\ lock \in Crews \cup {Nobody}
  /\ pc \in [Crews -> {"idle", "waiting", "ready", "refused"} \cup Holding]
  /\ got \in [Crews -> 0..MaxGen]
  /\ using \in [Crews -> [source: {"none", "key", "oauth", "ambient"}, gen: 0..MaxGen]]

Init ==
  /\ cred = None /\ ambient \in BOOLEAN
  /\ valid = 0 /\ issued = 0 /\ lock = Nobody
  /\ pc = [c \in Crews |-> "idle"] /\ got = [c \in Crews |-> 0]
  /\ using = [c \in Crews |-> Unsent]
  /\ signedIn = FALSE /\ lost = FALSE

Goto(c, s) == pc' = [pc EXCEPT ![c] = s]
Use(c, source, gen) == using' = [using EXCEPT ![c] = [source |-> source, gen |-> gen]]

-----------------------------------------------------------------------------
(* A request reads the store once, without the lock *)
Resolve(c) ==
  /\ pc[c] = "idle"
  /\ CASE cred.kind = "key" -> Goto(c, "ready") /\ Use(c, "key", 0)
       [] cred.kind = "oauth" /\ cred.fresh -> Goto(c, "ready") /\ Use(c, "oauth", cred.gen)
       [] cred.kind = "oauth" /\ ~cred.fresh -> Goto(c, "waiting") /\ UNCHANGED using
       [] cred.kind = "none" /\ ambient -> Goto(c, "ready") /\ Use(c, "ambient", 0)
       [] OTHER -> Goto(c, "refused") /\ UNCHANGED using
  /\ UNCHANGED <<cred, ambient, valid, issued, lock, got, signedIn, lost>>

Acquire(c) ==
  /\ pc[c] = "waiting" /\ lock = Nobody
  /\ lock' = c /\ Goto(c, "holding")
  /\ UNCHANGED <<cred, ambient, valid, issued, got, using, signedIn, lost>>

(* Under the lock, look again: another crew may have refreshed, or the sovereign signed out *)
Recheck(c) ==
  /\ pc[c] = "holding"
  /\ CASE cred.kind /= "oauth" -> Goto(c, "idle") /\ lock' = Nobody /\ UNCHANGED using
       [] cred.kind = "oauth" /\ cred.fresh ->
            Goto(c, "ready") /\ lock' = Nobody /\ Use(c, "oauth", cred.gen)
       [] OTHER -> Goto(c, "exchanging") /\ UNCHANGED <<lock, using>>
  /\ UNCHANGED <<cred, ambient, valid, issued, got, signedIn, lost>>

(* The provider swaps the refresh token for a new one, and the old one dies *)
Rotate(c) ==
  /\ pc[c] = "exchanging" /\ cred.gen = valid /\ issued < MaxGen
  /\ issued' = issued + 1 /\ valid' = issued + 1
  /\ got' = [got EXCEPT ![c] = issued + 1] /\ Goto(c, "persisting")
  /\ UNCHANGED <<cred, ambient, lock, using, signedIn, lost>>

(* The provider refuses a dead refresh token, or cannot be reached. The store stays as it is *)
RefreshFails(c) ==
  /\ pc[c] = "exchanging"
  /\ Goto(c, "refused") /\ lock' = Nobody
  /\ UNCHANGED <<cred, ambient, valid, issued, got, using, signedIn, lost>>

(* The provider rotated the token, and its reply never arrived *)
ReplyLost(c) ==
  /\ pc[c] = "exchanging" /\ cred.gen = valid /\ issued < MaxGen
  /\ issued' = issued + 1 /\ valid' = issued + 1
  /\ Goto(c, "refused") /\ lock' = Nobody /\ lost' = TRUE
  /\ UNCHANGED <<cred, ambient, got, using, signedIn>>

Persist(c) ==
  /\ pc[c] = "persisting"
  /\ cred' = [kind |-> "oauth", gen |-> got[c], fresh |-> TRUE]
  /\ Goto(c, "ready") /\ Use(c, "oauth", got[c])
  /\ lock' = Nobody /\ got' = [got EXCEPT ![c] = 0]
  /\ UNCHANGED <<ambient, valid, issued, signedIn, lost>>

(* The request goes out, or its refusal is shown; the crew may ask again *)
Send(c) ==
  /\ pc[c] \in {"ready", "refused"}
  /\ Goto(c, "idle") /\ using' = [using EXCEPT ![c] = Unsent]
  /\ UNCHANGED <<cred, ambient, valid, issued, lock, got, signedIn, lost>>

(* The process dies. The system frees its lock; a token it had not stored is gone *)
Crash(c) ==
  /\ pc[c] \in {"waiting"} \cup Holding
  /\ Goto(c, "idle") /\ got' = [got EXCEPT ![c] = 0]
  /\ lock' = IF lock = c THEN Nobody ELSE lock
  /\ lost' = (lost \/ pc[c] = "persisting")
  /\ UNCHANGED <<cred, ambient, valid, issued, using, signedIn>>

-----------------------------------------------------------------------------
(* The sovereign's own writes take the lock too *)
Login ==
  /\ lock = Nobody /\ issued < MaxGen
  /\ issued' = issued + 1 /\ valid' = issued + 1
  /\ cred' = [kind |-> "oauth", gen |-> issued + 1, fresh |-> TRUE]
  /\ signedIn' = TRUE /\ lost' = FALSE
  /\ UNCHANGED <<ambient, lock, pc, got, using>>

SetKey ==
  /\ lock = Nobody /\ cred.kind /= "key"
  /\ cred' = [kind |-> "key", gen |-> 0, fresh |-> TRUE]
  /\ signedIn' = TRUE
  /\ UNCHANGED <<ambient, valid, issued, lock, pc, got, using, lost>>

Logout ==
  /\ lock = Nobody /\ cred.kind /= "none"
  /\ cred' = None /\ signedIn' = FALSE
  /\ UNCHANGED <<ambient, valid, issued, lock, pc, got, using, lost>>

Expire ==
  /\ cred.kind = "oauth" /\ cred.fresh
  /\ cred' = [cred EXCEPT !.fresh = FALSE]
  /\ UNCHANGED <<ambient, valid, issued, lock, pc, got, using, signedIn, lost>>

Step(c) == Resolve(c) \/ Recheck(c) \/ Rotate(c) \/ RefreshFails(c) \/ Persist(c) \/ Send(c)

Next ==
  \/ \E c \in Crews : Step(c) \/ Acquire(c) \/ ReplyLost(c) \/ Crash(c)
  \/ Login \/ SetKey \/ Logout \/ Expire

Spec == Init /\ [][Next]_vars
        /\ \A c \in Crews : WF_vars(Step(c)) /\ SF_vars(Acquire(c))

-----------------------------------------------------------------------------
\* At most one refresh is in flight, and it holds the lock
OneRefresh == \A c \in Crews : pc[c] \in Holding => lock = c

\* Short of a crash or a lost reply, the stored token is the one the provider accepts
StoredIsValid ==
  (cred.kind = "oauth" /\ ~lost /\ \A c \in Crews : pc[c] /= "persisting") => cred.gen = valid

\* A refresh that ends after a logout does not sign the sovereign back in
LogoutSticks == ~signedIn => cred.kind = "none"

\* A request that uses the environment's key found nothing stored
StoredOwnsProvider ==
  [][\A c \in Crews :
       (using'[c].source = "ambient" /\ using[c].source /= "ambient") => cred.kind = "none"]_vars

\* An OAuth token goes out only if it is the stored one, and fresh when it was taken
OnlyFreshIsUsed ==
  [][\A c \in Crews :
       (using'[c].source = "oauth" /\ using[c].source /= "oauth")
         => cred'.fresh /\ cred'.gen = using'[c].gen]_vars

\* A token another crew just refreshed is used, not rotated again
RefreshOnlyStale ==
  [][\A c \in Crews :
       (pc'[c] = "exchanging" /\ pc[c] /= "exchanging") => ~cred.fresh]_vars

\* A request never waits for its credential forever
Settles == \A c \in Crews : (pc[c] = "waiting") ~> (pc[c] \in {"idle", "ready", "refused"})
=============================================================================
