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
(* A sleep has a budget only when the user set one (Cap). Without one it   *)
(* ends by itself: each phase runs once, then the report (SleepEnds). The  *)
(* same spec is checked both ways, here and in DreamingUncapped.           *)
(*                                                                         *)
(* Applying changes (replacing planks) happens only after the dream ends   *)
(* and while nobody is sailing. SelfImprove.tla decides what may be        *)
(* applied.                                                                *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS IdleT,        \* this much idle time allows sleep
          Pressure,     \* this much experience (finished runs) must pile up
          Gap,          \* minimum gap between two sleeps
          Cap,          \* budget for one sleep, or NoCap
          NoCap,        \* the user set no budget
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
  arrivals

vars == <<mode, user, crew, idle, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

TypeOK ==
  /\ mode \in {"awake", "dreaming"}
  /\ user \in BOOLEAN /\ crew \in BOOLEAN
  /\ idle \in 0..IdleT /\ pressure \in 0..Pressure /\ since \in 0..Gap
  /\ alarm \in BOOLEAN
  /\ phase \in {"none", "replay", "abstract", "rehearse", "anticipate", "report"}
  /\ spent \in Nat
  /\ staged \in BOOLEAN /\ plank \in {0, 1}
  /\ arrivals \in 0..MaxArrivals

Init ==
  /\ mode = "awake" /\ user = TRUE /\ crew = FALSE
  /\ idle = 0 /\ pressure = 0 /\ alarm = FALSE /\ since = Gap
  /\ phase = "none" /\ spent = 0 /\ staged = FALSE /\ plank = 0
  /\ arrivals = 0

Cap1(x, m) == IF x < m THEN x + 1 ELSE m

(* When the user returns, the dream yields at once. Progress stays in phase *)
UserArrive ==
  /\ ~user /\ arrivals < MaxArrivals
  /\ user' = TRUE /\ idle' = 0 /\ mode' = "awake"
  /\ arrivals' = arrivals + 1
  /\ UNCHANGED <<crew, pressure, alarm, since, phase, spent, staged, plank>>

UserLeave ==
  /\ user /\ user' = FALSE
  /\ UNCHANGED <<mode, crew, idle, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

(* A Crew's voyage also comes before the dream. Once enough experience has piled up, a Crew
   that sails with nobody aboard waits until Theseus has slept, so that Crews running nonstop
   cannot keep it awake. Work the user is there for never waits: they leave sooner or later,
   and Theseus sleeps then *)
CrewStart ==
  /\ ~crew /\ (user \/ pressure < Pressure)
  /\ crew' = TRUE /\ idle' = 0 /\ mode' = "awake"
  /\ UNCHANGED <<user, pressure, alarm, since, phase, spent, staged, plank, arrivals>>

CrewEnd ==
  /\ crew /\ crew' = FALSE /\ pressure' = Cap1(pressure, Pressure)
  /\ UNCHANGED <<mode, user, idle, alarm, since, phase, spent, staged, plank, arrivals>>

Tick ==
  /\ (idle < IdleT /\ ~user /\ ~crew) \/ since < Gap
  /\ idle' = IF ~user /\ ~crew THEN Cap1(idle, IdleT) ELSE idle
  /\ since' = Cap1(since, Gap)
  /\ UNCHANGED <<mode, user, crew, pressure, alarm, phase, spent, staged, plank, arrivals>>

Alarm ==
  /\ ~alarm /\ alarm' = TRUE
  /\ UNCHANGED <<mode, user, crew, idle, pressure, since, phase, spent, staged, plank, arrivals>>

Sailing == user \/ crew

(* Fall asleep: nobody is sailing, the gap has passed, and either the time has come or it is idle enough with enough piled up *)
CanSleep ==
  /\ mode = "awake" /\ ~Sailing /\ since = Gap /\ ~staged
  /\ pressure > 0
  /\ (alarm \/ (idle = IdleT /\ pressure = Pressure))

FallAsleep ==
  /\ CanSleep
  /\ mode' = "dreaming"
  /\ phase' = IF phase = "none" THEN "replay" ELSE phase   \* a dream that yielded resumes
  /\ UNCHANGED <<user, crew, idle, pressure, alarm, since, spent, staged, plank, arrivals>>

(* One dream phase. When the budget runs out, skip the remaining phases and go to report *)
DreamStep ==
  /\ mode = "dreaming" /\ phase /= "report"
  /\ IF Cap = NoCap \/ spent < Cap
       THEN /\ spent' = spent + 1 /\ phase' = NextPhase(phase)
       ELSE /\ phase' = "report" /\ UNCHANGED spent
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, staged, plank, arrivals>>

(* Write the report and wake up. Digested experience is cleared; changes wait to be applied *)
Wake ==
  /\ mode = "dreaming" /\ phase = "report"
  /\ mode' = "awake" /\ phase' = "none" /\ spent' = 0
  /\ pressure' = 0 /\ alarm' = FALSE /\ since' = 0 /\ idle' = 0
  /\ staged' = TRUE
  /\ UNCHANGED <<user, crew, plank, arrivals>>

(* Plank replacement: outside a dream, only while nobody is sailing *)
Apply ==
  /\ staged /\ mode = "awake" /\ ~Sailing
  /\ staged' = FALSE /\ plank' = 1 - plank
  /\ UNCHANGED <<mode, user, crew, idle, pressure, alarm, since, phase, spent, arrivals>>

Next ==
  \/ UserArrive \/ UserLeave \/ CrewStart \/ CrewEnd \/ Tick \/ Alarm
  \/ FallAsleep \/ DreamStep \/ Wake \/ Apply

Spec == Init /\ [][Next]_vars
        /\ WF_vars(UserLeave) /\ WF_vars(CrewEnd) /\ WF_vars(Tick)
        /\ WF_vars(FallAsleep) /\ WF_vars(DreamStep) /\ WF_vars(Wake) /\ WF_vars(Apply)

-----------------------------------------------------------------------------
\* If anyone is sailing, Theseus is awake (Article 1: the user comes first)
SailingMeansAwake == Sailing => mode = "awake"

\* One sleep never exceeds its budget (Article 6)
DreamWithinBudget == Cap = NoCap \/ spent <= Cap

\* With or without one, each phase before the report runs at most once in a sleep
EachPhaseOnce == spent < Len(Phases)

\* and only a budget leaves one out
OnlyABudgetCuts == (Cap = NoCap /\ phase = "report") => spent = Len(Phases) - 1

\* No plank replacement while sailing
NoSwapWhileSailing == [][plank' /= plank => ~Sailing /\ mode = "awake"]_vars

\* Sleep always ends with a report (Article 5)
WakeOnlyAfterReport == [][mode = "dreaming" /\ mode' = "awake" /\ ~Sailing' => phase = "report"]_vars

\* While the user is aboard, no pile of experience keeps a Crew in port (Article 1)
UserNeverWaits == (user /\ ~crew) => ENABLED CrewStart

\* With nobody aboard, no Crew sails past a full pile of experience
SleepBeforeAutonomy == [][~crew /\ crew' => user \/ pressure < Pressure]_vars

\* When experience piles up and things eventually go idle, Theseus sleeps and applies the dream
PressureIsDigested == (pressure = Pressure) ~> (pressure = 0)
StagedIsApplied    == staged ~> ~staged

\* A sleep ends by itself, whatever it may spend
SleepEnds == (mode = "dreaming") ~> (mode = "awake")
=============================================================================
