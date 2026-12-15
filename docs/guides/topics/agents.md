# Agents and the tool server

```sh
corrode mcp                                  # serve the commands as tools
```

`corrode mcp` speaks the Model Context Protocol over standard input and
output. Each tool is one of the commands above and returns the same JSON
report; pictures it makes come back as images, so an agent that can see
looks at its render, its comparison or the split storyboard directly. To
add it to a client that reads an `mcpServers` list:

```json
{ "mcpServers": { "corrode": { "command": "corrode", "args": ["mcp"] } } }
```

Every tool and what it takes is on the [tools](../reference/tools.md) page.

## How an agent works with it

1. `corrode_example` or `corrode_schema` shows the format. The agent writes
   the project file itself: it is plain JSON.
2. `corrode_validate` says which shots can be filmed as described, and what
   is wrong with those that cannot.
3. `corrode_shot` measures a shot without rendering it, or renders it and
   sends the picture back.
4. `corrode_compare` puts a shot next to its storyboard panel or still, with
   a number for how well the outlines line up.
5. `corrode_patch` changes a little at a time and says which shots it touched.
6. `corrode_notes` gives what a person said while watching in the viewer.

Corrode has no AI model in it and never guesses: what a tool cannot place it
says so, and leaves to the agent.

## Without the tool server

Every command takes `--json` and prints one JSON value. On failure that is
`{"error": "..."}` and the exit code is 1. The whole of this site is also one
plain file for reading: [llms-full.txt](../llms-full.txt), with an index in
[llms.txt](../llms.txt).
