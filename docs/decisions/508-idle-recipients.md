# The To field takes the state filter Idle (NeoTech/agent-swarm#508)

The request is in NeoTech/agent-swarm#508. These points were not in it.
`uma-tbacon` took each one alone.

**Status**: proposed.

## The filter text is `state:idle`, and the name `idle` also finds it

Chosen: the filter has the token `state:idle`. The To field finds it when the
search is a start of the token, or when the search is the name `idle`. The
filter is a match after the agents, so an agent with the ID or the alias
`idle` still comes first. A text such as `t` does not find the filter, so the
old search keys do not change.

Dropped: the bare word `idle` as the only form. An agent can have that ID, and
the field would then have two meanings for one text.

## Idle is the Doing rule of the fleet, for agents that can take work

Chosen: one function, `Model::idle`. An agent is Idle when its Doing line is
`idle`, the To field lists it, its live state is not `gone`, its role is not a
service (`reader`, `admin`, `console`) and it is not this console. The Doing
line is the state that the console already shows for "has no job".

Dropped: the live state `idle` of the broker (an open stream with no recent
traffic). An agent with an open issue can be quiet, and the operator asks for
the agents with no job. Also dropped: a change of the `d` filter of the fleet
list to this function. The web console shares the `d` rule (#263), and the
issue does not ask for a change of the list.

## The confirmed names are the group

Chosen: the question lists the members at Enter. `y` sends only to them. Each
member is checked again just before its own send. A member that is not Idle
then is skipped with the reason `not Idle at send time`. An agent that became
Idle after the question gets no message: the operator did not see its name.

Dropped: read the members again at `y` and add new ones. The operator would
send to a name that the question did not show.

## The large-group limit is 10

Chosen: `LARGE_GROUP = 10`. Above it, a second `y` is necessary. A test pins
the value.

Dropped: a limit from the fleet size. A fixed number is easier to read and to
test.

## One send at a time, through the existing request

Chosen: the event loop sends the next message when the broker answers the
last one (`Model::sent` gives the next request). Each message gets a new retry
key. The worker thread, the renewal of the console token and the broker do not
change.

Dropped: all requests at once. A failure in the middle would leave an unknown
number of stored messages.

## A failed send stops the group

Chosen: a failed send keeps its receiver and its retry key, as a single send
does (`A new send retries ...`). The next Enter sends to that receiver again
with the same key, so the broker stores it one time, and then the group
continues.

Dropped: skip the failed receiver and continue. After an unknown result, a
later send by hand would have a new key and could store the message two times.
