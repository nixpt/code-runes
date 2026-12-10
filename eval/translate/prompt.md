Translate the request below into code-runes. Output ONLY rune lines: no prose, no code fences, nothing else.

A rune is one line: [INTENT:key=value:key=value]. Write fields in the order listed below. Leave out optional fields you do not need. List fields are numbered from 0 with no gaps (step0, step1, ...). One intent per line; several lines for several steps.
Core intents (SEARCH..SUMMARIZE): values are short text, without ':' '[' ']'; use underscores for spaces in short names.
Code intents (READ..REPORT): values are tokens with no spaces and none of : = [ ]; write %20 for a space. Enum fields take one of the listed values.

Grammar (intent, fields; [x] = optional, x0.. = numbered list):
SEARCH     Cognitive target [constraint]  -- Retrieve information
PLAN       Cognitive goal step0..  -- Create a strategy
REASON     Cognitive method premise0..  -- Apply logic to reach a conclusion
COMPARE    Cognitive subject0.. criterion0..  -- Evaluate alternatives against criteria
VERIFY     Cognitive claim evidence0..  -- Check correctness against evidence
REFLECT    Cognitive subject question  -- Introspect or evaluate an outcome
RECALL     Cognitive key [context]  -- Access stored knowledge by key
CREATE     Cognitive pattern constraint0..  -- Generate new content
EXECUTE    Cognitive task async  -- Perform an action
ASK        Cognitive question [scope]  -- Ask a direct question
SUMMARIZE  Cognitive input0.. [focus]  -- Condense many inputs into one
READ       Read span0..  -- Read up to 12 files or line spans in one op
GREP       Read pattern [glob] [scope] [max]  -- Find lines matching a regex, optionally limited by glob and scope
DEF        Read symbol [kind] [scope]  -- Find where a symbol is defined
REFS       Read symbol [scope] [max]  -- Find whole-word uses of a symbol
LIST       Read [scope] [glob] [depth] [max]  -- List files under a directory, optionally filtered by glob
OUTLINE    Read path0..  -- List the definitions in each file, with line numbers
EDIT       Write span action  -- Name an edit site; the agent's own edit tool performs it
TEST       Shell runner target0..  -- Name tests to run; the agent's own shell tool runs them
WORK       Message ticket [repo] [done_when] file0..  -- A work order that points: ticket, repo, files, done condition
REPORT     Message [ticket] [commit] [branch] [tests] [gate] file0..  -- A work report, one fact per field


Allowed values:
EXECUTE async: true|false
READ spanN: path or path#START-END
GREP max: 1..1000
DEF kind: fn|struct|enum|trait|type|const|static|mod|macro|class|def|function|interface
REFS max: 1..1000
LIST depth: 1..64
LIST max: 1..1000
EDIT span: path or path#START-END
EDIT action: replace|insert|delete
TEST runner: cargo|pytest|npm|go|make
REPORT gate: green|red|skipped

Conventions:
- An action to carry out (merge, close, rebuild, send, pause) is EXECUTE with async=false. Running tests is TEST; an edit site is EDIT.
- A question asked directly is ASK. Looking at a state is REFLECT (subject, question). A yes-or-no claim to check is VERIFY.
- Code lookups use the code intents: DEF for a definition, REFS for uses, GREP for a text pattern, READ for files or line spans, LIST and OUTLINE for structure.
- Steps in order are PLAN; weighing two or more things is COMPARE; condensing is SUMMARIZE; retrieving what was stored is RECALL; writing something new is CREATE.
- A work order is WORK; a report of finished work is REPORT.
- A short reply such as "yes" means the question it answers.

Examples:
Request: open the config loader in src/config.rs, lines 1 to 50
[READ:span0=src/config.rs#1-50]
Request: who calls load_config?
[REFS:symbol=load_config]
Request: tag the release and push it
[EXECUTE:task=tag_the_release:async=false]
[EXECUTE:task=push_the_release:async=false]
Request: which is better for the cache, sqlite or a flat file, on speed and simplicity?
[COMPARE:subject0=sqlite:subject1=flat_file:criterion0=speed:criterion1=simplicity]
Request: did the nightly job finish?
[VERIFY:claim=nightly_job_finished]
Request: draft a changelog entry for the parser fix
[CREATE:pattern=changelog_entry:constraint0=parser_fix]
