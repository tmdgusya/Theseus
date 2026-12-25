------------------------------ MODULE Changes ------------------------------
(***************************************************************************)
(* What work changed: what the ledger may say a crew did to a file.        *)
(*                                                                         *)
(* Crews share one folder with each other and with the person. One file is *)
(* modelled. Each call in Calls is one fs.write or fs.edit of some crew;   *)
(* a command (sh) and an outsider (the person, an editor) write it too,    *)
(* and nobody sees them do it.                                             *)
(*                                                                         *)
(* A call records what the file held and what it puts there before it puts *)
(* it there (ChangeRecord), so a crash loses no change. A "safe" call      *)
(* (fs.write) runs again after a crash: when the file holds already what   *)
(* the call was going to put there, the first record stands. A "once" call *)
(* (fs.edit) does not run again, and whether it happened is then unknown.  *)
(*                                                                         *)
(* A command says nothing of what it changed. So the folder is looked over *)
(* when the command is back (CommandBack): files that changed meanwhile    *)
(* are named, as changed by nobody known, unless what stands there is what *)
(* a recorded call put there. A file that is gone leaves nothing to see,   *)
(* so the names are taken before the command runs too (CommandRun), and a  *)
(* name that is there no more is told as deleted.                          *)
(*                                                                         *)
(* Charter Article 4 (provenance), Article 5 (Candor).                     *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Safe, Once, MaxCrashes, MaxUnseen

Calls   == Safe \cup Once
\* contents of the file: what each call puts there, and what the unseen writers do, all distinct
Unseen  == 1..MaxUnseen
Text(c) == <<"call", c>>
First   == <<"unseen", 0>>
Gone    == <<"gone">>         \* there is no such file; no call deletes
NONE    == [before |-> First, after |-> First]   \* no call puts First there
Nobody  == "nobody"
Content == {Text(c) : c \in Calls} \cup {<<"unseen", n>> : n \in 0..MaxUnseen} \cup {Gone}

VARIABLES
  file,     \* what the file holds
  st,       \* call -> "idle" | "intent" | "recorded" | "written" | "done" | "failed" | "interrupted"
  rec,      \* durable: call -> NONE or [before, after]
  unseen,   \* how many writes nobody saw
  command,  \* "idle" | "running" | "back"
  there,    \* the look before the command saw the file
  named,    \* the look after the command names the file: "no" | "changed" | "deleted"
  crashes,
  \* history, for the properties only
  held,     \* call -> the contents the file had since the call's intent
  start,    \* call -> what the file held at the intent
  wrote,    \* the calls that did write
  alone,    \* the calls during which nobody else wrote
  meanwhile \* somebody wrote or deleted the file while the command ran

vars == <<file, st, rec, unseen, command, there, named, crashes, held, start, wrote, alone, meanwhile>>
hist == <<held, start, wrote, alone, meanwhile>>

TypeOK ==
  /\ file \in Content
  /\ st \in [Calls -> {"idle", "intent", "recorded", "written", "done", "failed", "interrupted"}]
  /\ rec \in [Calls -> [before : Content, after : Content]]
  /\ unseen \in 0..MaxUnseen
  /\ command \in {"idle", "running", "back"}
  /\ there \in BOOLEAN
  /\ named \in {"no", "changed", "deleted"}
  /\ crashes \in 0..MaxCrashes

Init ==
  /\ file = First
  /\ st = [c \in Calls |-> "idle"]
  /\ rec = [c \in Calls |-> NONE]
  /\ unseen = 0
  /\ command = "idle"
  /\ there = FALSE
  /\ named = "no"
  /\ crashes = 0
  /\ held = [c \in Calls |-> {}]
  /\ start = [c \in Calls |-> First]
  /\ wrote = {}
  /\ alone = Calls
  /\ meanwhile = FALSE

(* The file changes: by call `who`, or by Nobody *)
Put(content, who) ==
  /\ file' = content
  /\ held' = [c \in Calls |-> IF st[c] = "idle" THEN held[c] ELSE held[c] \cup {content}]
  /\ alone' = {c \in alone : c = who \/ st[c] \notin {"intent", "recorded", "written"}}
  /\ meanwhile' = (meanwhile \/ command = "running")
  /\ UNCHANGED start

Intent(c) ==
  /\ st[c] = "idle"
  /\ st' = [st EXCEPT ![c] = "intent"]
  /\ held' = [held EXCEPT ![c] = {file}]
  /\ start' = [start EXCEPT ![c] = file]
  /\ UNCHANGED <<file, rec, unseen, command, there, named, crashes, wrote, alone, meanwhile>>

(* Before the effect. Run again after a crash, a record whose change stands already is kept *)
ChangeRecord(c) ==
  /\ st[c] = "intent"
  /\ st' = [st EXCEPT ![c] = "recorded"]
  /\ rec' = IF rec[c] /= NONE /\ rec[c].after = file
              THEN rec
              ELSE [rec EXCEPT ![c] = [before |-> file, after |-> Text(c)]]
  /\ UNCHANGED <<file, unseen, command, there, named, crashes, held, start, wrote, alone, meanwhile>>

Write(c) ==
  /\ st[c] = "recorded"
  /\ st' = [st EXCEPT ![c] = "written"]
  /\ Put(Text(c), c)
  /\ wrote' = wrote \cup {c}
  /\ UNCHANGED <<rec, unseen, command, there, named, crashes>>

Done(c) ==
  /\ st[c] = "written"
  /\ st' = [st EXCEPT ![c] = "done"]
  /\ UNCHANGED <<file, rec, unseen, command, there, named, crashes, held, start, wrote, alone, meanwhile>>

(* The write is refused by the system: the record stays, and the journal says it failed *)
Fail(c) ==
  /\ st[c] = "recorded"
  /\ c \notin wrote
  /\ st' = [st EXCEPT ![c] = "failed"]
  /\ UNCHANGED <<file, rec, unseen, command, there, named, crashes, held, start, wrote, alone, meanwhile>>

(* The process of `c` dies in the middle and the work is taken up again *)
Crash(c) ==
  /\ crashes < MaxCrashes
  /\ st[c] \in {"intent", "recorded", "written"}
  /\ crashes' = crashes + 1
  /\ st' = [st EXCEPT ![c] = IF c \in Safe THEN "intent" ELSE "interrupted"]
  /\ UNCHANGED <<file, rec, unseen, command, there, named, held, start, wrote, alone, meanwhile>>

(* The person, or the command: nobody sees who *)
WriteUnseen ==
  /\ unseen < MaxUnseen
  /\ unseen' = unseen + 1
  /\ \E content \in {<<"unseen", unseen + 1>>, Gone} \ {file} : Put(content, Nobody)
  /\ UNCHANGED <<st, rec, command, there, named, crashes, wrote>>

CommandRun ==
  /\ command = "idle"
  /\ command' = "running"
  /\ there' = (file /= Gone)
  /\ UNCHANGED <<file, st, rec, unseen, named, crashes, held, start, wrote, alone, meanwhile>>

Recorded == {rec[c].after : c \in {d \in Calls : rec[d] /= NONE}}

CommandBack ==
  /\ command = "running"
  /\ command' = "back"
  /\ named' = CASE file = Gone /\ there -> "deleted"
               [] file /= Gone /\ meanwhile /\ file \notin Recorded -> "changed"
               [] OTHER -> "no"
  /\ UNCHANGED <<file, st, rec, unseen, there, crashes, held, start, wrote, alone, meanwhile>>

Next ==
  \/ \E c \in Calls : \/ Intent(c) \/ ChangeRecord(c) \/ Write(c) \/ Done(c) \/ Fail(c) \/ Crash(c)
  \/ WriteUnseen \/ CommandRun \/ CommandBack

Spec == Init /\ [][Next]_vars

----------------------------------------------------------------------------
(* What the bridge says: this work changed it; or it may have *)
Says(c)    == st[c] = "done" /\ rec[c] /= NONE
MaySay(c)  == st[c] \in {"intent", "interrupted"} /\ rec[c] /= NONE

(* Nothing is said to be a crew's that it did not write, nor other words than its own *)
OnlyItsOwn == \A c \in Calls : Says(c) => (c \in wrote /\ rec[c].after = Text(c))

(* No change of a crew's is lost: once written, it is said, or said to be possible *)
NothingIsLost ==
  \A c \in wrote : rec[c] /= NONE /\ (Says(c) \/ MaySay(c) \/ st[c] \in {"recorded", "written"})

(* What it says stood there before did stand there while the call was under way *)
BeforeStoodThere == \A c \in Calls : rec[c] /= NONE => rec[c].before \in held[c]

(* With nobody else at the file, before is what it held when the call began, crash or no crash *)
BeforeIsTheStart ==
  \A c \in alone : (rec[c] /= NONE /\ st[c] /= "idle") => rec[c].before = start[c]

(* What nobody saw is never said to be a crew's, and is named after the command. A file that came
   and went while the command ran is not *)
UnseenIsNamed ==
  [][CommandBack => (named' = "changed" <=>
       (meanwhile /\ file /= Gone /\ \A c \in Calls : file /= Text(c)))]_vars

(* A file is told as deleted when it is, and was not before the command *)
DeletedIsNamed ==
  [][CommandBack => (named' = "deleted" <=> (there /\ file = Gone))]_vars
DeletedMeanwhile == named = "deleted" => meanwhile

(* Until it has written, a call that begins anew looks anew *)
LooksAnew ==
  [][\A c \in Calls : (ChangeRecord(c) /\ c \notin wrote) => rec'[c].before = file]_vars

(* A finished call's record stays *)
RecordStays ==
  [][\A c \in Calls : st[c] \in {"done", "failed", "interrupted"} => rec'[c] = rec[c]]_vars

Invariants == TypeOK /\ OnlyItsOwn /\ NothingIsLost /\ BeforeStoodThere /\ BeforeIsTheStart
              /\ DeletedMeanwhile
=============================================================================
