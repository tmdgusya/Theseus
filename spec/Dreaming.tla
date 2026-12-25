------------------------------ MODULE Dreaming ------------------------------
(***************************************************************************)
(* Theseus's sleep: when it falls asleep, what it does in a dream, and     *)
(* when it replaces planks.                                                *)
(*                                                                         *)
(* While awake (while the user or a Crew is active) Theseus does not       *)
(* replace planks. Sleep starts at a scheduled time, or when it has been   *)
(* idle long enough and enough experience has piled up to digest. When     *)
(* the user or a Crew becomes active, the dream yields at once, and its    *)
(* progress stays in the journal to resume in the next sleep.              *)
(*                                                                         *)
(* Dream phases                                                            *)
(*   replay     Replay: Ledger experience into Canon knowledge             *)
(*              (incremental Proposals)                                    *)
(*   abstract   Abstract: procedure candidates from repeated successful    *)
(*              scripts                                                    *)
(*   rehearse   Rehearse: test improvement candidates on the practice set  *)
(*   anticipate Anticipate: brief the next voyage ahead, refresh Index     *)
(*   report     Report: the morning report. Always runs, even when the     *)
(*              budget runs out (Article 5)                                *)
(*                                                                         *)
(* Enough experience holds crews in port until a sleep digests it. Work     *)
(* the user picks then is not refused: the pick calls the dream at once,   *)
(* the helm is lent to it, and the work sails when the dream is over. If   *)
(* the keeper of the dreams has failed there is no dream to wait for, and  *)
(* crews sail without one.                                                 *)
(*                                                                         *)
(* Applying changes (replacing planks) happens only after the dream ends   *)
(* and while nobody is sailing. SelfImprove.tla decides what may be        *)
(* applied.                                                                *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS IdleT,        \* this much idle time allows sleep
          Pressure,     \* this much experience (finished runs) must pile up
          Gap,          \* minimum gap between two sleeps
          Cap,          \* budget for one sleep
          MaxArrivals   \* cap on user visits, for model checking

Phases == <<"replay", "abstract", "rehearse", "anticipate", "report">>
NextPhase(p) == CASE p = "replay"     -> "abstract"
                  [] p = "abstract"   -> "rehearse"
                  [] p = "rehearse"   -> "anticipate"
                  [] p = "anticipate" -> "report"
                  [] OTHER            -> "report"

VARIABLES
  mode,        \* "awake" | "dreaming"
  user,        \* is the user present
  crew,        \* is a Crew sailing
  idle,        \* idle time (capped at IdleT)
  pressure,    \* runs finished since the last sleep (capped at Pressure)
  alarm,       \* the scheduled time has come
  since,       \* time since the last sleep (capped at Gap)
  phase,       \* dream phase. "none" means no dream in progress
  spent,       \* budget spent in this sleep
  staged,      \* changes made by a dream wait to be applied
  plank,       \* a bit that flips on every plank replacement (for observation)
  waits,       \* work the user picked waits in port for the dream to end
  kept,        \* somebody keeps the dreams: FALSE once the keeper has failed
  arrivals

vars == <<mode, user, crew, idle, pressure, alarm, since, phase, spent, staged, plank, waits, kept, arrivals>>

TypeOK ==
  /\ mode \in {"awake", "dreaming"}
  /\ user \in BOOLEAN /\ crew \in BOOLEAN
  /\ idle \in 0..IdleT /\ pressure \in 0..Pressure /\ since \in 0..Gap
  /\ alarm \in BOOLEAN
  /\ phase \in {"none", "replay", "abstract", "rehearse", "anticipate", "report"}
  /\ spent \in 0..Cap
  /\ waits \in BOOLEAN /\ kept \in BOOLEAN
  /\ staged \in BOOLEAN /\ plank \in {0, 1}
  /\ arrivals \in 0..MaxArrivals

Init ==
  /\ mode = "awake" /\ user = TRUE /\ crew = FALSE
  /\ idle = 0 /\ pressure = 0 /\ alarm = FALSE /\ since = Gap
  /\ phase = "none" /\ spent = 0 /\ staged = FALSE /\ plank = 0
  /\ waits = FALSE /\ kept = TRUE
  /\ arrivals = 0

Cap1(x, m) == IF x < m THEN x + 1 ELSE m

(* When the user returns, the dream yields at once. Progress stays in phase. *)
(* While work they picked waits for the dream, what they say does not take   *)
(* the helm back: calling the dream off each time would keep the work ashore *)
UserArrive ==
  /\ ~user /\ ~waits /\ arrivals < MaxArrivals
  /\ user' = TRUE /\ idle' = 0 /\ mode' = "awake"
  /\ arrivals' = arrivals + 1
  /\ UNCHANGED <<crew, pressure, alarm, since, phase, spent, staged, plank, waits, kept>>

UserLeave ==
  /\ user /\ user' = FALSE
  /\ UNCHANGED <<mode, crew, idle, pressure, alarm, since, phase, spent, staged, plank, waits, kept, arrivals>>

(* Enough experience holds crews in port, as long as somebody can digest it *)
Shut == pressure = Pressure /\ kept

(* A Crew's voyage also comes before the dream *)
CrewStart ==
  /\ ~crew /\ ~Shut
  /\ crew' = TRUE /\ idle' = 0 /\ mode' = "awake" /\ waits' = FALSE
  /\ UNCHANGED <<user, pressure, alarm, since, phase, spent, staged, plank, kept, arrivals>>

(* The user picks work while the port is shut. The pick stands, and it calls *)
(* the dream: they lend it the helm and bring its time forward               *)
Pick ==
  /\ ~crew /\ Shut /\ ~waits
  /\ waits' = TRUE /\ user' = FALSE /\ alarm' = TRUE /\ since' = Gap
  /\ UNCHANGED <<mode, crew, idle, pressure, phase, spent, staged, plank, kept, arrivals>>

(* The waiting work is stopped, or the standing order that started it is over *)
TakeBack ==
  /\ waits /\ waits' = FALSE
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, phase, spent, staged, plank, kept, arrivals>>

(* The keeper cannot go on: no more dreams until the next start *)
KeeperFails ==
  /\ kept /\ kept' = FALSE
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, phase, spent, staged, plank, waits, arrivals>>

CrewEnd ==
  /\ crew /\ crew' = FALSE /\ pressure' = Cap1(pressure, Pressure)
  /\ UNCHANGED <<mode, user, idle, alarm, since, phase, spent, staged, plank, waits, kept, arrivals>>

Tick ==
  /\ (idle < IdleT /\ ~user /\ ~crew) \/ since < Gap
  /\ idle' = IF ~user /\ ~crew THEN Cap1(idle, IdleT) ELSE idle
  /\ since' = Cap1(since, Gap)
  /\ UNCHANGED <<mode, user, crew, pressure, alarm, phase, spent, staged, plank, waits, kept, arrivals>>

Alarm ==
  /\ ~alarm /\ alarm' = TRUE
  /\ UNCHANGED <<mode, user, crew, idle, pressure, since, phase, spent, staged, plank, waits, kept, arrivals>>

Sailing == user \/ crew

(* Fall asleep: nobody is sailing, the gap has passed, and either the time has come or it is idle enough with enough piled up *)
CanSleep ==
  /\ kept /\ mode = "awake" /\ ~Sailing /\ since = Gap /\ ~staged
  /\ pressure > 0
  /\ (alarm \/ (idle = IdleT /\ pressure = Pressure))

FallAsleep ==
  /\ CanSleep
  /\ mode' = "dreaming"
  /\ phase' = IF phase = "none" THEN "replay" ELSE phase   \* a dream that yielded resumes
  /\ UNCHANGED <<user, crew, idle, pressure, alarm, since, spent, staged, plank, waits, kept, arrivals>>

(* One dream phase. When the budget runs out, skip the remaining phases and go to report *)
DreamStep ==
  /\ kept /\ mode = "dreaming" /\ phase /= "report"
  /\ IF spent < Cap
       THEN /\ spent' = spent + 1 /\ phase' = NextPhase(phase)
       ELSE /\ phase' = "report" /\ UNCHANGED spent
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, staged, plank, waits, kept, arrivals>>

(* Write the report and wake up. Digested experience is cleared; changes wait to be applied *)
Wake ==
  /\ kept /\ mode = "dreaming" /\ phase = "report"
  /\ mode' = "awake" /\ phase' = "none" /\ spent' = 0
  /\ pressure' = 0 /\ alarm' = FALSE /\ since' = 0 /\ idle' = 0
  /\ staged' = TRUE
  /\ UNCHANGED <<user, crew, plank, waits, kept, arrivals>>

(* Plank replacement: outside a dream, only while nobody is sailing *)
Apply ==
  /\ kept /\ staged /\ mode = "awake" /\ ~Sailing
  /\ staged' = FALSE /\ plank' = 1 - plank
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, phase, spent, waits, kept, arrivals>>

Next ==
  \/ UserArrive \/ UserLeave \/ CrewStart \/ CrewEnd \/ Tick \/ Alarm
  \/ Pick \/ TakeBack \/ KeeperFails
  \/ FallAsleep \/ DreamStep \/ Wake \/ Apply

Spec == Init /\ [][Next]_vars
        /\ WF_vars(UserLeave) /\ WF_vars(CrewEnd) /\ WF_vars(Tick)
        /\ WF_vars(FallAsleep) /\ WF_vars(DreamStep) /\ WF_vars(Wake) /\ WF_vars(Apply)
        /\ WF_vars(waits /\ CrewStart)

-----------------------------------------------------------------------------
\* If anyone is sailing, Theseus is awake (Article 1: the user comes first)
SailingMeansAwake == Sailing => mode = "awake"

\* One sleep never exceeds its budget (Article 6)
DreamWithinBudget == spent <= Cap

\* No plank replacement while sailing
NoSwapWhileSailing == [][plank' /= plank => ~Sailing /\ mode = "awake"]_vars

\* Sleep always ends with a report (Article 5)
WakeOnlyAfterReport == [][mode = "dreaming" /\ mode' = "awake" /\ ~Sailing' => phase = "report"]_vars

\* No crew sails past a sleep that is due (unless nobody can dream)
SleepsFirst == [][~crew /\ crew' => pressure < Pressure \/ ~kept]_vars

\* While picked work waits, the dream it waits for has the helm and is due
WaitingCallsTheDream == waits => (~user /\ alarm) \/ pressure < Pressure

\* What the user says meanwhile does not call that dream off
CalledDreamRunsOn ==
  [][mode = "dreaming" /\ mode' = "awake" /\ waits /\ kept => phase = "report"]_vars

\* When experience piles up and things eventually go idle, Theseus sleeps and applies the dream
PressureIsDigested == (pressure = Pressure /\ kept) ~> (pressure = 0 \/ ~kept)
StagedIsApplied    == (staged /\ kept) ~> (~staged \/ ~kept)

\* Work the user picked never waits for ever: it sails, or it was taken back
PickedWorkSails == waits ~> ~waits
=============================================================================
