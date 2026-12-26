---------------------------- MODULE MemoryProof ----------------------------
(***************************************************************************)
(* The safety properties of Memory.tla, proved with TLAPS for any number   *)
(* of records, conversations, words, processes, crashes and lost indexes.  *)
(* spec/prove.sh checks the proof. TLC does not read this module, and what *)
(* must happen some day (MemoryProgress.tla) is not proved here.           *)
(***************************************************************************)
EXTENDS Memory, SequenceTheorems, TLAPS

---------------------------------------------------------------------------
\* What a search holds, at each point of it

Good(s, r) ==
    /\ r.asOf \in Nat /\ r.asOf <= Len(s)
    /\ r.src \in 1..r.asOf
    /\ r.rec = s[r.src]
    /\ s[r.src].kind \in Indexed
    /\ r.state = State(s, r.asOf, r.src)

FindInv(f) ==
    /\ f.pc \in {"idle", "asked", "looked", "answered"}
    /\ f.asked \in Nat /\ f.asked <= Len(source)
    /\ f.pc # "answered" => f.got = {} /\ f.says = "nothing"
    /\ f.pc \in {"idle", "asked"} => f.cand = {}
    /\ f.pc = "looked" =>
        /\ \A i \in f.cand : i \in 1..Len(source) /\ Matches(i, f.word)
        /\ f.ok =>
            /\ \A i \in f.cov : i \in 1..Len(source)
            /\ f.cand = {} => \A i \in f.cov : ~Matches(i, f.word)
            /\ ~f.more => \A i \in f.cov : Matches(i, f.word) => i \in f.cand
    /\ f.pc = "answered" =>
        /\ f.asOf \in Nat /\ f.asked <= f.asOf /\ f.asOf <= Len(source)
        /\ \A r \in f.got : Good(source, r) /\ f.asked <= r.asOf
        /\ f.says = "none" => \A i \in 1..f.asOf : ~Matches(i, f.word)
        /\ f.full /\ ~f.more =>
            \A i \in 1..f.asOf : Matches(i, f.word) => \E r \in f.got : r.src = i
    /\ f.pc # "idle" => \A i \in 1..f.asked :
        source[i].conv = f.conv /\ source[i].kind \in Indexed /\ i >= f.kept => i \in f.recent

WorkInv ==
    /\ \A p \in Procs : work[p].on => work[p].upto \in Nat /\ work[p].upto <= Len(source)
    /\ \A p, q \in Procs :
        work[p].on /\ work[q].on /\ work[p].gen = index.gen /\ work[q].gen = index.gen => p = q
    /\ \A p \in Procs : work[p].on => work[p].gen \in Nat /\ work[p].gen <= index.gen
    /\ ~index.ok => \A p \in Procs : work[p].on => work[p].gen # index.gen

Fields == {"pc", "conv", "word", "asked", "kept", "recent", "ok", "cand", "cov", "more",
           "got", "says", "full", "asOf"}

Types ==
    /\ source \in Seq(Record)
    /\ DOMAIN from = Convs
    /\ index = [ok |-> index.ok, gen |-> index.gen, entries |-> index.entries, done |-> index.done]
    /\ index.ok \in BOOLEAN /\ index.gen \in Nat
    /\ DOMAIN work = Procs /\ work = [p \in Procs |-> work[p]]
    /\ find = [p \in Procs |-> find[p]]
    /\ \A p \in Procs : find[p] = [x \in Fields |-> find[p][x]]

IndexInv ==
    /\ \A i \in index.done : i \in 1..Len(source)
    /\ index.entries = Build(source, index.done)

Inv ==
    /\ Types /\ IndexInv /\ WorkInv
    /\ \A p \in Procs : FindInv(find[p])
    /\ \A p \in Procs \ Talkers : find[p] = Quiet
    /\ WorldIsPicked

---------------------------------------------------------------------------
\* The source grows at its end: what stood there stands there

Grows(s, t) ==
    /\ s \in Seq(Record) /\ t \in Seq(Record)
    /\ Len(s) <= Len(t)
    /\ \A i \in 1..Len(s) : t[i] = s[i]

LEMMA AppendGrows ==
    ASSUME NEW s \in Seq(Record), NEW r \in Record
    PROVE  Grows(s, Append(s, r)) /\ Len(Append(s, r)) = Len(s) + 1
BY DEF Grows

LEMMA StateStays ==
    ASSUME NEW s, NEW t, Grows(s, t), NEW n \in Nat, n <= Len(s), NEW i \in 1..n
    PROVE  State(s, n, i) = State(t, n, i)
<1>1. \A j \in 1..n : t[j] = s[j]
  BY LenProperties DEF Grows
<1>2. PickedBy(s, n, i) <=> PickedBy(t, n, i)
  BY <1>1 DEF PickedBy
<1>3. OrderedBy(s, n, i) <=> OrderedBy(t, n, i)
  BY <1>1 DEF OrderedBy
<1>4. ReplacedBy(s, n, i) <=> ReplacedBy(t, n, i)
  BY <1>1 DEF ReplacedBy
<1> QED BY <1>1, <1>2, <1>3, <1>4 DEF State

LEMMA GoodStays ==
    ASSUME NEW s, NEW t, Grows(s, t), NEW r, Good(s, r)
    PROVE  Good(t, r)
<1>1. r.asOf \in Nat /\ r.asOf <= Len(s) /\ r.src \in 1..r.asOf
  BY DEF Good
<1>2. State(s, r.asOf, r.src) = State(t, r.asOf, r.src)
  BY <1>1, StateStays
<1>3. Len(s) \in Nat /\ Len(t) \in Nat /\ Len(s) <= Len(t) /\ t[r.src] = s[r.src]
  BY <1>1, LenProperties DEF Grows
<1> QED BY <1>1, <1>2, <1>3 DEF Good

LEMMA BuildStays ==
    ASSUME NEW s, NEW t, Grows(s, t), NEW D, \A i \in D : i \in 1..Len(s)
    PROVE  Build(s, D) = Build(t, D)
<1>1. \A i \in D : t[i] = s[i]
  BY DEF Grows
<1>2. \A i \in D : Entry(s, i) = Entry(t, i)
  BY <1>1 DEF Entry
<1>3. {j \in D : s[j].kind \in Indexed} = {j \in D : t[j].kind \in Indexed}
  BY <1>1
<1> QED BY <1>2, <1>3 DEF Build

LEMMA BuildUnion ==
    ASSUME NEW s, NEW D, NEW E
    PROVE  Build(s, D \cup E) = Build(s, D) \cup Build(s, E)
BY DEF Build

LEMMA FindStays ==
    ASSUME source \in Seq(Record), source' \in Seq(Record), Grows(source, source'),
           NEW f, FindInv(f)
    PROVE  FindInv(f)'
<1>1. Len(source) \in Nat /\ Len(source') \in Nat /\ Len(source) <= Len(source')
  BY LenProperties DEF Grows
<1>2. \A i \in 1..Len(source) : source'[i] = source[i]
  BY DEF Grows
<1>3. \A r : Good(source, r) => Good(source', r)
  BY GoodStays
<1>4. \A i \in 1..Len(source) : \A w : Matches(i, w)' <=> Matches(i, w)
  BY <1>2 DEF Matches
<1>5. f.asked \in Nat /\ f.asked <= Len(source') BY <1>1 DEF FindInv
<1>6. ASSUME f.pc = "looked"
      PROVE  /\ \A i \in f.cand : i \in 1..Len(source') /\ Matches(i, f.word)'
             /\ f.ok =>
                 /\ \A i \in f.cov : i \in 1..Len(source')
                 /\ f.cand = {} => \A i \in f.cov : ~Matches(i, f.word)'
                 /\ ~f.more => \A i \in f.cov : Matches(i, f.word)' => i \in f.cand
  BY <1>1, <1>4, <1>6 DEF FindInv
<1>7. ASSUME f.pc = "answered"
      PROVE  /\ f.asOf \in Nat /\ f.asked <= f.asOf /\ f.asOf <= Len(source')
             /\ \A r \in f.got : Good(source', r) /\ f.asked <= r.asOf
             /\ f.says = "none" => \A i \in 1..f.asOf : ~Matches(i, f.word)'
             /\ f.full /\ ~f.more =>
                 \A i \in 1..f.asOf : Matches(i, f.word)' => \E r \in f.got : r.src = i
  <2>1. f.asOf \in Nat /\ f.asked <= f.asOf /\ f.asOf <= Len(source) BY <1>7 DEF FindInv
  <2>2. \A i \in 1..f.asOf : i \in 1..Len(source) BY <1>1, <2>1
  <2>3. \A r \in f.got : Good(source', r) /\ f.asked <= r.asOf BY <1>3, <1>7 DEF FindInv
  <2> QED BY <1>1, <1>4, <1>7, <2>1, <2>2, <2>3 DEF FindInv
<1>8. f.pc # "idle" => \A i \in 1..f.asked :
        source'[i].conv = f.conv /\ source'[i].kind \in Indexed /\ i >= f.kept => i \in f.recent
  <2>1. \A i \in 1..f.asked : i \in 1..Len(source) BY <1>1 DEF FindInv
  <2> QED BY <1>2, <2>1 DEF FindInv
<1>9. f.pc \in {"idle", "asked", "looked", "answered"} /\ (f.pc \in {"idle", "asked"} => f.cand = {})
      /\ (f.pc # "answered" => f.got = {} /\ f.says = "nothing")
  BY DEF FindInv
<1> QED BY <1>5, <1>6, <1>7, <1>8, <1>9 DEF FindInv

---------------------------------------------------------------------------
THEOREM InitInv == Init => Inv
<1> SUFFICES ASSUME Init PROVE Inv OBVIOUS
<1>1. source \in Seq(Record) /\ Len(source) = 0 BY DEF Init
<1>2. Types
  <2>1. find = [p \in Procs |-> Quiet] /\ work = [p \in Procs |-> Idle] /\ DOMAIN from = Convs
    BY DEF Init
  <2>2. Quiet = [x \in Fields |-> Quiet[x]] BY DEF Quiet, Fields
  <2>3. \A p \in Procs : find[p] = Quiet BY <2>1
  <2>4. find = [p \in Procs |-> find[p]] /\ work = [p \in Procs |-> work[p]] /\ DOMAIN work = Procs
    BY <2>1
  <2>5. \A p \in Procs : find[p] = [x \in Fields |-> find[p][x]] BY <2>2, <2>3
  <2>6. index = [ok |-> FALSE, gen |-> 0, entries |-> {}, done |-> {}] BY DEF Init
  <2> QED BY <1>1, <2>1, <2>4, <2>5, <2>6 DEF Types
<1>3. IndexInv BY DEF Init, IndexInv, Build
<1>4. WorkInv BY <1>1 DEF Init, WorkInv, Idle
<1>5. \A p \in Procs : FindInv(find[p])
  BY <1>1 DEF Init, FindInv, Quiet
<1> QED BY <1>2, <1>3, <1>4, <1>5, TalkersAreProcs DEF Init, Inv, WorldIsPicked

LEMMA CommitInv ==
    ASSUME Inv, NEW r \in Record, Commit1(r)
    PROVE  Inv'
<1>1. source \in Seq(Record) /\ source' = Append(source, r) /\ source' \in Seq(Record)
  BY DEF Inv, Types, Commit1
<1>2. Grows(source, source') /\ Len(source) \in Nat /\ Len(source') = Len(source) + 1
  BY <1>1, AppendGrows, LenProperties
<1>3. UNCHANGED <<world, from, index, work, find>>
  BY DEF Commit1
<1>4. Types' BY <1>1, <1>3 DEF Inv, Types
<1>5. IndexInv'
  BY <1>2, <1>3, BuildStays DEF Inv, IndexInv
<1>6. WorkInv' BY <1>2, <1>3 DEF Inv, WorkInv
<1>7. \A p \in Procs : FindInv(find[p])'
  BY <1>1, <1>2, <1>3, FindStays DEF Inv
<1>8. WorldIsPicked'
  BY <1>2, <1>3 DEF Inv, WorldIsPicked, Grows
<1> QED BY <1>3, <1>4, <1>5, <1>6, <1>7, <1>8 DEF Inv, FindInv, Quiet

LEMMA OutsideInv == Inv /\ Outside => Inv'
<1> SUFFICES ASSUME Inv, Outside PROVE Inv' OBVIOUS
<1>0. source \in Seq(Record) /\ Len(source) \in Nat /\ \A i \in 1..Len(source) : source[i] \in Record
  BY LenProperties, ElementOfSeq DEF Inv, Types
<1>1. CASE \E k \in Plain \cup Hidden, c \in Convs, w \in Words : Write(k, c, w)
  BY <1>1, CommitInv DEF Write, Record, Kinds
<1>2. CASE \E c \in Convs, w \in Words, old \in 0..Len(source) : Offer(c, w, old)
  BY <1>0, <1>2, CommitInv DEF Offer, Record, Kinds, Cards
<1>3. CASE \E o \in 1..Len(source) : Pick(o) \/ Order(o)
  <2> PICK o \in 1..Len(source) : Pick(o) \/ Order(o) BY <1>3
  <2>1. source[o].conv \in Convs /\ source[o].word \in Words /\ o \in Nat
    BY <1>0 DEF Record
  <2> QED BY <2>1, CommitInv DEF Pick, Order, Record, Kinds, Cards
<1>4. CASE \E i \in 1..Len(source) : Inscribe(i)
  <2> PICK i \in 1..Len(source) : Inscribe(i) BY <1>4
  <2>1. UNCHANGED <<source, from, index, work, find>> /\ WorldIsPicked'
    BY DEF Inscribe, Inv, WorldIsPicked
  <2> QED BY <2>1 DEF Inv, Types, IndexInv, WorkInv, FindInv, Matches
<1>5. CASE \E c \in Convs, i \in 1..Len(source) : Drop(c, i)
  <2>1. UNCHANGED <<source, world, index, work, find>> /\ DOMAIN from' = Convs
    BY <1>5 DEF Drop, Inv, Types
  <2> QED BY <2>1 DEF Inv, Types, IndexInv, WorkInv, FindInv, Matches, WorldIsPicked
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>5 DEF Outside

---------------------------------------------------------------------------
LEMMA BeginInv == ASSUME Inv, NEW p \in Procs, IndexBegin(p) PROVE Inv'
<1>0. Len(source) \in Nat BY LenProperties DEF Inv, Types
<1>1. UNCHANGED <<source, world, from, find>> BY DEF IndexBegin
<1>2. Types' BY <1>1 DEF Inv, Types, IndexBegin
<1>3. IndexInv' BY <1>1 DEF Inv, IndexInv, IndexBegin, Build
<1>4. WorkInv'
  <2>1. index'.gen = index.gen /\ index'.ok BY DEF IndexBegin, Inv, Types
  <2>2. work'[p] = [on |-> TRUE, gen |-> index.gen, upto |-> Len(source)]
        /\ \A q \in Procs : q # p => work'[q] = work[q]
    BY DEF IndexBegin, Inv, Types
  <2>3. \A q \in Procs : ~(work[q].on /\ work[q].gen = index.gen)
    BY DEF IndexBegin, Locked
  <2>4. index.gen \in Nat BY DEF Inv, Types
  <2> QED BY <1>0, <1>1, <2>1, <2>2, <2>3, <2>4 DEF Inv, WorkInv
<1> QED BY <1>1, <1>2, <1>3, <1>4 DEF Inv, FindInv, Matches, WorldIsPicked

LEMMA IndexCommitInv ==
    ASSUME Inv, NEW p \in Procs, NEW D \in SUBSET (1..work[p].upto), IndexCommit(p, D)
    PROVE  Inv'
<1>0. Len(source) \in Nat BY LenProperties DEF Inv, Types
<1>1. UNCHANGED <<source, world, from, find>> BY DEF IndexCommit
<1>2. work' = [work EXCEPT ![p] = Idle] BY DEF IndexCommit
<1>3. index'.gen = index.gen /\ index'.ok = index.ok BY DEF IndexCommit, Inv, Types
<1>4. Types' BY <1>1, <1>2 DEF Inv, Types, IndexCommit
<1>5. WorkInv' BY <1>1, <1>2, <1>3 DEF Inv, Types, WorkInv, Idle
<1>6. IndexInv'
  <2>1. CASE work[p].gen = index.gen
    <3>1. index'.entries = index.entries \cup Build(source, D) /\ index'.done = index.done \cup D
      BY <2>1 DEF IndexCommit, Inv, Types
    <3>2. \A i \in D : i \in 1..Len(source)
      BY <1>0 DEF IndexCommit, Inv, WorkInv
    <3> QED BY <1>1, <3>1, <3>2, BuildUnion DEF Inv, IndexInv
  <2>2. CASE work[p].gen # index.gen
    BY <1>1, <2>2 DEF IndexCommit, Inv, IndexInv
  <2> QED BY <2>1, <2>2
<1> QED BY <1>1, <1>4, <1>5, <1>6 DEF Inv, FindInv, Matches, WorldIsPicked

LEMMA LostInv == ASSUME Inv, IndexLost PROVE Inv'
<1>1. UNCHANGED <<source, world, from, work, find>>
      /\ index' = [ok |-> FALSE, gen |-> index.gen + 1, entries |-> {}, done |-> {}]
  BY DEF IndexLost
<1>2. Types' BY <1>1 DEF Inv, Types
<1>3. IndexInv' BY <1>1 DEF IndexInv, Build
<1>4. WorkInv' BY <1>1 DEF Inv, Types, WorkInv
<1> QED BY <1>1, <1>2, <1>3, <1>4 DEF Inv, FindInv, Matches, WorldIsPicked

---------------------------------------------------------------------------
\* The steps of a search change find[p] and nothing else

LEMMA OneFind ==
    ASSUME Inv, NEW p \in Procs, UNCHANGED <<source, world, from, index>>, WorkInv',
           DOMAIN work' = Procs, work' = [q \in Procs |-> work'[q]],
           NEW f, find' = [find EXCEPT ![p] = f],
           f = [x \in Fields |-> f[x]], FindInv(f), p \notin Talkers => f = Quiet
    PROVE  Inv'
<1>1. find'[p] = f /\ \A q \in Procs : q # p => find'[q] = find[q] BY DEF Inv, Types
<1>2. Types' BY <1>1 DEF Inv, Types
<1>3. \A q \in Procs : FindInv(find'[q])
  BY <1>1 DEF Inv
<1>4. \A q \in Procs : FindInv(find[q])'
  BY <1>3 DEF FindInv, Matches
<1> QED BY <1>1, <1>2, <1>4 DEF Inv, IndexInv, WorldIsPicked, Quiet

LEMMA AskInv == ASSUME Inv, NEW p \in Procs, NEW c \in Convs, NEW w \in Words, Ask(p, c, w) PROVE Inv'
<1> DEFINE f == [Quiet EXCEPT !.pc = "asked", !.conv = c, !.word = w, !.asked = Len(source),
                              !.kept = from[c], !.recent = Recent(source, from[c], c)]
<1>0. Len(source) \in Nat BY LenProperties DEF Inv, Types
<1>1. find' = [find EXCEPT ![p] = f] /\ UNCHANGED <<source, world, from, index, work>> /\ p \in Talkers
  BY DEF Ask
<1>2. f = [x \in Fields |-> f[x]] BY DEF Quiet, Fields
<1>3. FindInv(f)
  <2>1. \A i \in 1..Len(source) : source[i].conv = c /\ source[i].kind \in Indexed /\ i >= from[c]
            => i \in Recent(source, from[c], c)
    BY <1>0 DEF Recent
  <2> QED BY <1>0, <2>1 DEF FindInv, Quiet
<1>4. WorkInv' BY <1>1 DEF Inv, WorkInv
<1> HIDE DEF f
<1> QED BY <1>1, <1>2, <1>3, <1>4, OneFind DEF Inv, Types

LEMMA LookInv == ASSUME Inv, NEW p \in Procs, NEW H, Look(p, H) PROVE Inv'
<1> DEFINE g == find[p]
           f == [g EXCEPT !.pc = "looked", !.ok = TRUE, !.cand = H, !.cov = index.done,
                          !.more = (H # Hits(g.word))]
<1>1. UNCHANGED <<source, world, from, index, work>> /\ WorkInv' BY DEF Look, Inv, WorkInv
<1>2. p \in Talkers BY DEF Look, Inv, Quiet
<1>3. find' = [find EXCEPT ![p] = f] BY DEF Look, Inv, Types
<1>4. f = [x \in Fields |-> f[x]] BY DEF Inv, Types, Fields
<1>5. \A i : i \in Hits(g.word) <=> i \in index.done /\ Matches(i, g.word)
  BY DEF Hits, Matches, Inv, IndexInv, Build, Entry
<1>6. FindInv(g) /\ g.pc = "asked" BY DEF Inv, Look
<1>7. /\ f.pc = "looked" /\ f.ok /\ f.cand = H /\ f.cov = index.done /\ f.more = (H # Hits(g.word))
      /\ f.word = g.word /\ f.asked = g.asked /\ f.got = g.got /\ f.says = g.says
      /\ f.conv = g.conv /\ f.kept = g.kept /\ f.recent = g.recent
  BY DEF Inv, Types, Fields
<1>8. H \subseteq Hits(g.word) /\ (H = {} => Hits(g.word) = {}) BY DEF Look
<1>9. \A i \in index.done : i \in 1..Len(source) BY DEF Inv, IndexInv
<1> HIDE DEF f
<1>10. \A i \in f.cand : i \in 1..Len(source) /\ Matches(i, f.word) BY <1>5, <1>7, <1>8, <1>9
<1>11. f.cand = {} => \A i \in f.cov : ~Matches(i, f.word) BY <1>5, <1>7, <1>8
<1>12. ~f.more => \A i \in f.cov : Matches(i, f.word) => i \in f.cand BY <1>5, <1>7
<1>13. FindInv(f) BY <1>6, <1>7, <1>9, <1>10, <1>11, <1>12 DEF FindInv
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>13, OneFind DEF Inv, Types

LEMMA LookFailsInv == ASSUME Inv, NEW p \in Procs, LookFails(p) PROVE Inv'
<1> DEFINE g == find[p]
           f == [g EXCEPT !.pc = "looked", !.ok = FALSE]
<1>1. UNCHANGED <<source, world, from, index, work>> /\ WorkInv' BY DEF LookFails, Inv, WorkInv
<1>2. p \in Talkers BY DEF LookFails, Inv, Quiet
<1>3. find' = [find EXCEPT ![p] = f] BY DEF LookFails, Inv, Types
<1>4. f = [x \in Fields |-> f[x]] BY DEF Inv, Types, Fields
<1>5. FindInv(g) /\ g.pc = "asked" BY DEF Inv, LookFails
<1>6. /\ f.pc = "looked" /\ f.ok = FALSE /\ f.cand = g.cand
      /\ f.word = g.word /\ f.asked = g.asked /\ f.got = g.got /\ f.says = g.says
      /\ f.conv = g.conv /\ f.kept = g.kept /\ f.recent = g.recent
  BY DEF Inv, Types, Fields
<1> HIDE DEF f
<1>7. FindInv(f) BY <1>5, <1>6 DEF FindInv
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>7, OneFind DEF Inv, Types

LEMMA ResultIsGood ==
    ASSUME NEW s, Len(s) \in Nat, NEW i \in 1..Len(s), s[i].kind \in Indexed
    PROVE  Good(s, Result(s, Len(s), i)) /\ Result(s, Len(s), i).src = i
           /\ Result(s, Len(s), i).asOf = Len(s)
BY DEF Good, Result

LEMMA ResolveInv == ASSUME Inv, NEW p \in Procs, Resolve(p) PROVE Inv'
<1> DEFINE n == Len(source)
           g == find[p]
           full == g.ok /\ Covers(g.cov, n)
           f == [g EXCEPT !.pc = "answered", !.asOf = n, !.full = full,
                       !.got = {Result(source, n, i) : i \in g.cand},
                       !.says = IF g.cand # {} THEN "found" ELSE IF full THEN "none" ELSE "unknown",
                       !.cand = {}, !.cov = {}]
<1>0. n \in Nat BY LenProperties DEF Inv, Types
<1>1. UNCHANGED <<source, world, from, index, work>> /\ WorkInv' BY DEF Resolve, Inv, WorkInv
<1>2. p \in Talkers BY DEF Resolve, Inv, Quiet
<1>3. find' = [find EXCEPT ![p] = f] BY DEF Resolve, Inv, Types
<1>4. f = [x \in Fields |-> f[x]] BY DEF Inv, Types, Fields
<1>5. FindInv(g) /\ g.pc = "looked" BY DEF Inv, Resolve
<1>6. /\ f.pc = "answered" /\ f.asOf = n /\ f.full = full /\ f.asked = g.asked /\ f.word = g.word
      /\ f.got = {Result(source, n, i) : i \in g.cand} /\ f.more = g.more
      /\ f.says = (IF g.cand # {} THEN "found" ELSE IF full THEN "none" ELSE "unknown")
      /\ f.conv = g.conv /\ f.kept = g.kept /\ f.recent = g.recent
  BY DEF Inv, Types, Fields
<1>7. \A r \in f.got : Good(source, r) /\ f.asked <= r.asOf
  BY <1>0, <1>5, <1>6, ResultIsGood DEF FindInv, Matches
<1>8. full => \A i \in 1..n : Matches(i, g.word) => i \in g.cov
  BY DEF Covers, Matches
<1>9. f.says = "none" => \A i \in 1..n : ~Matches(i, f.word)
  BY <1>5, <1>6, <1>8 DEF FindInv
<1>10. f.full /\ ~f.more => \A i \in 1..n : Matches(i, f.word) => \E r \in f.got : r.src = i
  BY <1>0, <1>5, <1>6, <1>8, ResultIsGood DEF FindInv, Matches
<1>11. FindInv(f)
  BY <1>0, <1>5, <1>6, <1>7, <1>9, <1>10 DEF FindInv
<1> HIDE DEF f
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>11, OneFind DEF Inv, Types

LEMMA ReadInv == ASSUME Inv, NEW p \in Procs, NEW i, Read(p, i) PROVE Inv'
<1> DEFINE n == Len(source)
           g == find[p]
           f == [g EXCEPT !.got = @ \cup {Result(source, n, j) : j \in Near(i)}]
<1>0. n \in Nat BY LenProperties DEF Inv, Types
<1>1. UNCHANGED <<source, world, from, index, work>> /\ WorkInv' BY DEF Read, Inv, WorkInv
<1>2. p \in Talkers BY DEF Read, Inv, Quiet
<1>3. find' = [find EXCEPT ![p] = f] BY DEF Read, Inv, Types
<1>4. f = [x \in Fields |-> f[x]] BY DEF Inv, Types, Fields
<1>5. FindInv(g) /\ g.pc = "answered" BY DEF Inv, Read
<1>6. /\ f.pc = g.pc /\ f.asOf = g.asOf /\ f.full = g.full /\ f.asked = g.asked /\ f.word = g.word
      /\ f.got = g.got \cup {Result(source, n, j) : j \in Near(i)} /\ f.more = g.more
      /\ f.says = g.says /\ f.conv = g.conv /\ f.kept = g.kept /\ f.recent = g.recent
  BY DEF Inv, Types, Fields
<1>7. \A r \in f.got : Good(source, r) /\ f.asked <= r.asOf
  BY <1>0, <1>5, <1>6, ResultIsGood DEF FindInv, Near
<1>8. FindInv(f)
  BY <1>5, <1>6, <1>7 DEF FindInv
<1> HIDE DEF f
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>8, OneFind DEF Inv, Types

LEMMA CrashInv == ASSUME Inv, NEW p \in Procs, Crash(p) PROVE Inv'
<1> DEFINE g == find[p]
           f == IF g.pc = "idle" THEN g ELSE
             [g EXCEPT !.pc = "asked", !.ok = FALSE, !.cand = {}, !.cov = {}, !.more = FALSE,
                       !.got = {}, !.says = "nothing", !.full = FALSE, !.asOf = 0]
<1>1. UNCHANGED <<source, world, from, index>> /\ work' = [work EXCEPT ![p] = Idle] BY DEF Crash
<1>2. WorkInv' BY <1>1 DEF Inv, Types, WorkInv, Idle
<1>3. find' = [find EXCEPT ![p] = f] BY DEF Crash, Inv, Types
<1>4. f = [x \in Fields |-> f[x]] BY DEF Inv, Types, Fields
<1>5. FindInv(g) BY DEF Inv
<1>6. FindInv(f)
  BY <1>5 DEF FindInv, Inv, Types, Fields
<1>7. p \notin Talkers => f = Quiet BY DEF Inv, Quiet
<1>8. DOMAIN work' = Procs /\ work' = [q \in Procs |-> work'[q]] BY <1>1 DEF Inv, Types
<1> HIDE DEF f
<1> QED BY <1>1, <1>2, <1>3, <1>4, <1>6, <1>7, <1>8, OneFind

LEMMA MemoryInv == Inv /\ MemoryStep => Inv'
BY BeginInv, IndexCommitInv, LostInv, AskInv, LookInv, LookFailsInv, ResolveInv, ReadInv, CrashInv DEF MemoryStep

LEMMA StutterInv == Inv /\ UNCHANGED vars => Inv'
BY DEF vars, Inv, Types, IndexInv, WorkInv, FindInv, Matches, WorldIsPicked

THEOREM Inductive == Spec => []Inv
<1>1. Inv /\ [Next]_vars => Inv' BY OutsideInv, MemoryInv, StutterInv DEF Next
<1> QED BY InitInv, <1>1, PTL DEF Spec

---------------------------------------------------------------------------
\* What was promised follows

THEOREM InvIsSafe == Inv => Safety
<1> SUFFICES ASSUME Inv PROVE Safety OBVIOUS
<1>0. Len(source) \in Nat BY LenProperties DEF Inv, Types
<1>1. IndexFromSource BY DEF Inv, IndexInv, IndexFromSource, Build, Entry
<1>2. SameWhenRebuilt
  <2>1. CaughtUp => index.done = 1..Len(source) BY DEF CaughtUp, Inv, IndexInv
  <2> QED BY <2>1 DEF Inv, IndexInv, SameWhenRebuilt
<1>3. \A p \in Procs : \A r \in find[p].got : Good(source, r) /\ find[p].asked <= r.asOf /\ find[p].asked \in Nat
  BY DEF Inv, FindInv
<1>4. HiddenStaysOut
  <2>1. \A k \in Indexed : k \notin Hidden BY KindsApart DEF Indexed
  <2>2. \A e \in index.entries : e.kind = source[e.src].kind /\ e.kind \in Indexed
    BY DEF Inv, IndexInv, Build, Entry
  <2> QED BY <1>3, <2>1, <2>2 DEF HiddenStaysOut, Good
<1>5. ResultsAreTraced BY <1>0, <1>3 DEF ResultsAreTraced, Good
<1>6. OnlyPicksAreDecisions
  <2> SUFFICES ASSUME NEW p \in Procs, NEW r \in find[p].got, r.state = "picked"
               PROVE  PickedBy(source, Len(source), r.src)
    BY DEF OnlyPicksAreDecisions
  <2>1. PickedBy(source, r.asOf, r.src) BY <1>3 DEF Good, State
  <2> QED BY <1>0, <1>3, <2>1 DEF Good, PickedBy
<1>7. StatesAreTrue BY <1>0, <1>3 DEF StatesAreTrue, Good
<1>8. NoneMeansNone BY <1>0 DEF Inv, FindInv, NoneMeansNone
<1>9. FullMeansAll BY DEF Inv, FindInv, FullMeansAll
<1>10. RecentGoesAlong BY DEF Inv, FindInv, RecentGoesAlong
<1>11. OnlyTalkersSearch BY DEF Inv, OnlyTalkersSearch
<1>12. WorldIsPicked BY DEF Inv
<1>13. OneWriter BY DEF Inv, WorkInv, OneWriter
<1> QED BY <1>1, <1>2, <1>4, <1>5, <1>6, <1>7, <1>8, <1>9, <1>10, <1>11, <1>12, <1>13 DEF Safety

THEOREM MemoryIsSafe == Spec => []Safety
BY Inductive, InvIsSafe, PTL

---------------------------------------------------------------------------
\* Whatever became of the index, and whoever holds its lock, an answer can take its next step

THEOREM AnswersCanGoOn == Spec => []NeverInTheWay
<1>1. Inv => NeverInTheWay
  <2> SUFFICES ASSUME Inv PROVE NeverInTheWay OBVIOUS
  <2>1. ASSUME NEW p \in Procs, find[p].pc = "asked" PROVE ENABLED LookFails(p)
    BY <2>1, ExpandENABLED DEF LookFails, vars
  <2>2. ASSUME NEW p \in Procs, find[p].pc = "looked" PROVE ENABLED Resolve(p)
    BY <2>2, ExpandENABLED DEF Resolve, vars
  <2> QED BY <2>1, <2>2 DEF NeverInTheWay
<1> QED BY <1>1, Inductive, PTL

THEOREM MemoryIsReadOnly == Spec => MemoryOnlyReads
<1>1. [Next]_vars => [UNCHANGED <<source, world>> \/ UNCHANGED memory]_vars
  BY DEF Next, Outside, MemoryStep, memory, vars, Write, Offer, Pick, Order, Commit1, Inscribe, Drop,
         IndexBegin, IndexCommit, IndexLost, Ask, Look, LookFails, Resolve, Read, Crash
<1> QED BY <1>1, PTL DEF Spec, MemoryOnlyReads

THEOREM SourceOnlyGrows == Spec => SourceStays
<1> DEFINE Stays == Len(source) <= Len(source') /\ \A i \in 1..Len(source) : source'[i] = source[i]
<1>1. Inv /\ [Next]_vars => [Stays]_vars
  <2> SUFFICES ASSUME Inv, Next PROVE Stays OBVIOUS
  <2>0. source \in Seq(Record) /\ Len(source) \in Nat /\ \A i \in 1..Len(source) : source[i] \in Record
    BY LenProperties, ElementOfSeq DEF Inv, Types
  <2>1. CASE UNCHANGED source BY <2>0, <2>1
  <2>2. ASSUME NEW r \in Record, Commit1(r) PROVE Stays
    BY <2>0, <2>2, AppendGrows DEF Commit1, Grows
  <2>3. CASE Outside
    <3>1. CASE \E k \in Plain \cup Hidden, c \in Convs, w \in Words : Write(k, c, w)
      BY <3>1, <2>2 DEF Write, Record, Kinds
    <3>2. CASE \E c \in Convs, w \in Words, old \in 0..Len(source) : Offer(c, w, old)
      BY <2>0, <3>2, <2>2 DEF Offer, Record, Kinds, Cards
    <3>3. CASE \E o \in 1..Len(source) : Pick(o) \/ Order(o)
      <4> PICK o \in 1..Len(source) : Pick(o) \/ Order(o) BY <3>3
      <4>1. source[o].conv \in Convs /\ source[o].word \in Words /\ o \in Nat BY <2>0 DEF Record
      <4> QED BY <4>1, <2>2 DEF Pick, Order, Record, Kinds, Cards
    <3>4. CASE \E i \in 1..Len(source) : Inscribe(i) BY <3>4, <2>1 DEF Inscribe
    <3>5. CASE \E c \in Convs, i \in 1..Len(source) : Drop(c, i) BY <3>5, <2>1 DEF Drop
    <3> QED BY <2>3, <3>1, <3>2, <3>3, <3>4, <3>5 DEF Outside
  <2>4. CASE MemoryStep
    BY <2>4, <2>1 DEF MemoryStep, IndexBegin, IndexCommit, IndexLost, Ask, Look, LookFails, Resolve, Read, Crash
  <2> QED BY <2>3, <2>4 DEF Next
<1> QED BY <1>1, Inductive, PTL DEF Spec, SourceStays
=============================================================================
