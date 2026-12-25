------------------------------ MODULE Opening ------------------------------
(***************************************************************************)
(* How a process opens the ledger while others write it.                   *)
(*                                                                         *)
(* One file is shared by every Theseus of a project, and one process at a  *)
(* time may write it. A commit waits for the disk, and a busy disk can     *)
(* make it wait longer than anyone has patience for. So opening a ledger   *)
(* that is as it should be must not need the write lock: only a process    *)
(* that has something to write waits for one.                              *)
(*                                                                         *)
(* Three things are brought up to date in turn: the ledger's schema, the   *)
(* tables a crate keeps beside it, and the budgets of the configuration.   *)
(* For each, a process looks without the lock. When something is behind it *)
(* takes the lock and looks again, because another may have done the work  *)
(* meanwhile, then writes it all in one commit.                            *)
(*                                                                         *)
(* A process that waited in vain says so and stops; it never opens a       *)
(* ledger it could not bring up to date (Article 5). A ledger that a newer *)
(* build wrote is refused and left as it is (Article 3).                   *)
(*                                                                         *)
(* Reading never waits for a writer: that is SQLite's WAL, assumed here    *)
(* and tested in crates/theseus-ledger/tests/opening.rs. Turning WAL on    *)
(* for a file that was just created is not modelled.                       *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
  Procs,       \* processes that open the ledger
  Older,       \* those of an older build, which know schema 1. The others know schema 2
  Elsewhere,   \* those under a configuration of their own, with other budgets
  Writer,      \* any process at work in a ledger it has open
  Nobody,      \* the lock's holder when it is free
  MaxCrashes

ASSUME Older \subseteq Procs /\ Elsewhere \subseteq Procs

Build  == [p \in Procs |-> IF p \in Older THEN 1 ELSE 2]
Config == [p \in Procs |-> IF p \in Elsewhere THEN 2 ELSE 1]

VARIABLES
  file,     \* what is committed: [schema, tables, budgets]
  lock,     \* who may write
  pc,       \* where each process stands
  layer,    \* what it is bringing up to date
  cause,    \* it looked and found something to write (for observation)
  crashes

vars == <<file, lock, pc, layer, cause, crashes>>

Layers == {"schema", "tables", "budgets"}
Ended  == {"open", "refused", "gaveup"}
Active == {"looking", "waiting", "holding", "written"}

Want(p, l) == CASE l = "schema"  -> Build[p]
                [] l = "tables"  -> 1
                [] l = "budgets" -> Config[p]

Settled(p) == file[layer[p]] = Want(p, layer[p])
Ahead(p)   == layer[p] = "schema" /\ file.schema > Build[p]
Behind(p)  == ~Settled(p) /\ ~Ahead(p)

TypeOK ==
  /\ file \in [schema: 0..2, tables: 0..1, budgets: 0..2]
  /\ lock \in Procs \cup {Writer, Nobody}
  /\ pc \in [Procs -> {"idle"} \cup Active \cup Ended]
  /\ layer \in [Procs -> Layers]
  /\ cause \in [Procs -> BOOLEAN]
  /\ crashes \in 0..MaxCrashes

\* A file of any age: new, left by an older build, or as it should be
Init ==
  /\ file \in [schema: 0..2, tables: 0..1, budgets: 0..2]
  /\ file.schema = 0 => file.tables = 0 /\ file.budgets = 0
  /\ lock = Nobody
  /\ pc = [p \in Procs |-> "idle"]
  /\ layer = [p \in Procs |-> "schema"]
  /\ cause = [p \in Procs |-> FALSE]
  /\ crashes = 0

Goto(p, s) == pc' = [pc EXCEPT ![p] = s]

\* On to the next layer, or done
Onward(p) ==
  CASE layer[p] = "schema"  -> Goto(p, "looking") /\ layer' = [layer EXCEPT ![p] = "tables"]
    [] layer[p] = "tables"  -> Goto(p, "looking") /\ layer' = [layer EXCEPT ![p] = "budgets"]
    [] layer[p] = "budgets" -> Goto(p, "open") /\ UNCHANGED layer

-----------------------------------------------------------------------------
Start(p) ==
  /\ pc[p] = "idle"
  /\ Goto(p, "looking")
  /\ UNCHANGED <<file, lock, layer, cause, crashes>>

\* Without the lock
Look(p) ==
  /\ pc[p] = "looking"
  /\ cause' = [cause EXCEPT ![p] = @ \/ Behind(p)]
  /\ CASE Settled(p) -> Onward(p)
       [] Ahead(p)   -> Goto(p, "refused") /\ UNCHANGED layer
       [] Behind(p)  -> Goto(p, "waiting") /\ UNCHANGED layer
  /\ UNCHANGED <<file, lock, crashes>>

Acquire(p) ==
  /\ pc[p] = "waiting" /\ lock = Nobody
  /\ lock' = p /\ Goto(p, "holding")
  /\ UNCHANGED <<file, layer, cause, crashes>>

\* Patience ran out while another held the lock
GiveUp(p) ==
  /\ pc[p] = "waiting" /\ lock /= Nobody
  /\ Goto(p, "gaveup")
  /\ UNCHANGED <<file, lock, layer, cause, crashes>>

\* Under the lock, look again. What is written then is seen by nobody else yet
LookAgain(p) ==
  /\ pc[p] = "holding"
  /\ CASE Settled(p) -> Onward(p) /\ lock' = Nobody
       [] Ahead(p)   -> Goto(p, "refused") /\ lock' = Nobody /\ UNCHANGED layer
       [] Behind(p)  -> Goto(p, "written") /\ UNCHANGED <<lock, layer>>
  /\ UNCHANGED <<file, cause, crashes>>

\* A schema change may rebuild what the crates' triggers read, so their tables are looked at anew
Commit(p) ==
  /\ pc[p] = "written"
  /\ file' = [file EXCEPT ![layer[p]] = Want(p, layer[p]),
                          !.tables = IF layer[p] = "schema" THEN 0
                                     ELSE IF layer[p] = "tables" THEN 1 ELSE @]
  /\ lock' = Nobody
  /\ Onward(p)
  /\ UNCHANGED <<cause, crashes>>

\* A process dies: the lock is the operating system's, and what it did not commit never was
Crash(p) ==
  /\ pc[p] \in Active /\ crashes < MaxCrashes
  /\ crashes' = crashes + 1
  /\ lock' = IF lock = p THEN Nobody ELSE lock
  /\ Goto(p, "idle")
  /\ layer' = [layer EXCEPT ![p] = "schema"]
  /\ cause' = [cause EXCEPT ![p] = FALSE]
  /\ UNCHANGED file

\* Others at work. Nothing says that a commit ever ends: the disk may hang
WriterTakes ==
  /\ lock = Nobody /\ lock' = Writer
  /\ UNCHANGED <<file, pc, layer, cause, crashes>>
WriterCommits ==
  /\ lock = Writer /\ lock' = Nobody
  /\ UNCHANGED <<file, pc, layer, cause, crashes>>

Step(p) == Look(p) \/ Acquire(p) \/ GiveUp(p) \/ LookAgain(p) \/ Commit(p)
Next == \/ \E p \in Procs : Start(p) \/ Step(p) \/ Crash(p)
        \/ WriterTakes \/ WriterCommits
Spec == Init /\ [][Next]_vars /\ \A p \in Procs : WF_vars(Step(p))

-----------------------------------------------------------------------------
\* Only a process with something to write waits for the lock, holds it, or fails for want of it.
\* So a ledger that is up to date opens whatever the others do (Article 5)
WaitsForCause ==
  \A p \in Procs : pc[p] \in {"waiting", "holding", "written", "gaveup"} => cause[p]

\* Whoever is writing has the lock, alone
WritesUnderLock ==
  \A p \in Procs : pc[p] \in {"holding", "written"} <=> lock = p

\* Work another process did meanwhile is not done twice
NeverTwice == \A p \in Procs : pc[p] = "written" => Behind(p)

\* A ledger never goes back to an older schema (Article 3)
SchemaOnlyGrows == [][file'.schema >= file.schema]_vars

\* A process goes on from a layer only when it was as this process wants it (Article 5)
PassesOnlySettled ==
  [][\A p \in Procs :
       pc[p] \in Active /\ (layer'[p] /= layer[p] \/ pc'[p] = "open") /\ pc'[p] /= "idle"
         => file'[layer[p]] = Want(p, layer[p])]_vars

\* Refused only for a ledger that a newer build wrote
RefusedForNewer == \A p \in Procs : pc[p] = "refused" => file.schema > Build[p]

\* What others see changes only when a process that has the lock commits and lets go of it
ChangedByCommit ==
  [][file' /= file => \E p \in Procs : lock = p /\ pc[p] = "written" /\ lock' = Nobody]_vars

\* Opening ends, even when a writer never lets go
OpeningEnds == \A p \in Procs : (pc[p] = "looking") ~> (pc[p] \in Ended \cup {"idle"})
=============================================================================
