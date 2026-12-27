# AI in SprockyCAD

Every agent, whichever model runs it and however it connects, works on a part
through the same few tools:

| Tool | What it does |
|---|---|
| `guide` | Returns the modelling guide ([AGENTS.md](AGENTS.md)): every command, with examples. |
| `get_part` | The part as it is: every feature in full, plus the body's volume, size and centre of mass. |
| `plan` | The agent says which building blocks it will make the part from. Shown as a checklist. |
| `apply` | Runs modelling commands in order; stops at the first that fails. A failed command changes nothing. |
| `tabs` | List the open tabs and the project's other files; bring one on screen; close one. |
| `new_project` | Create a project folder for a new design. |
| `new_part`, `save_part` | Start a new part in its own tab in the project folder; save the part on screen. |
| `assemble` | Put saved parts together in an assembly and mate them; with no arguments, read the assembly. |
| `inspect_part` | Everything about a saved part: full feature definitions, size, volume, every hole and shaft, flat faces, hole patterns, and the peaks of its outline (lobes, teeth, corners). |
| `knowledge` | List, read and write the project's knowledge notes. |
| `remember` | Keep a fact about the project for future sessions. |
| `print_check` | How the part would 3D print resting on each of its six sides: height, bed contact, and overhang needing support. |
| `look` | A picture of the part, for models that accept images. |
| `attachments` | The drawings or photos the person attached, for agents that cannot be sent pictures directly (Claude Code). |

## The assistant (in the app)

It is open when the app starts; the sparkle button at the top right, or
Ctrl/Cmd+J, closes and reopens it, and the app remembers which you left it.

- **Providers.** Claude (Anthropic's API) and anything that speaks the OpenAI
  chat format: DeepSeek, OpenAI, OpenRouter, Ollama, LM Studio. The gear opens
  the provider's name, address and API key; add as many as you like.
- **Models.** Type any model name, or pick from the list the provider reports.
- **Keys** are kept in the macOS Keychain, Windows Credential Manager, or on
  Linux the desktop's password store (through `secret-tool`), falling back to a
  file only you can read. `ANTHROPIC_API_KEY`, `DEEPSEEK_API_KEY` and the like
  are used when no key is saved.
- **Watching and steering.** Each change appears in the view as it is made and
  as a step in the chat. While the assistant works you can stop it, or send a
  note that reaches it at its next step. The arrow on a step goes back to just
  before it. Your own edits are allowed at any time; the assistant waits while
  you are in a sketch or a feature panel.
- **"This".** What you have selected (a feature, a face, edges) is sent
  along with your message, so "make this hole bigger" works. The line above
  the message box shows it; click it to leave the selection out.
- **Seeing what changed.** While changes wait for review, the 3D view tints
  surface that was added green and surface laid bare by a cut red, against
  the part as it was before the assistant started. "Hide colours" shows the
  part as it will be.
- **Working in what exists.** Every message tells the assistant what is on
  screen and which tabs are open. To change a part or assembly it brings the
  existing one on screen and changes that; it is told not to rebuild things
  under new names. An assembly that has a file is saved after each change the
  assistant makes to it, and open assemblies pick up a part as soon as it is
  saved.
- **Several parts.** When a design needs more than one part, the assistant
  starts each in its own tab, saves them into the project folder and puts
  them together in an assembly. Each tab keeps its own changes to review; a
  line above the message box says when other tabs have some. This needs a
  project folder: open one from the menu, or save a part once.
- **Memory.** Each project keeps a `.sprocky` folder with `notes.md` (facts
  the assistant was told to remember, or chose to; plain text you can edit)
  and every chat session. The clock button shows the notes and past
  sessions; click one to read it or carry on from it. Notes are given to the
  assistant at the start of each new session.
- **Understanding the project.** Each new session starts by being told what
  is in the project: its parts and assemblies, the notes, and the knowledge
  folder. The assistant is asked to study what bears on your request before
  asking you anything, and to judge the design as an engineer would: what a
  mechanism of this kind needs, counts and sizes that must agree, and parts
  that collide. An assembly's report lists pairs of parts whose material
  overlaps.
- **Knowledge folder.** `.sprocky/knowledge/` holds Markdown notes the
  assistant writes: formulas it used, datasheet figures with their sources,
  decisions and reasons, linked to each other with `[[note name]]`. They are
  listed under the clock button, and are plain files you can read, edit or
  add to.
- **Research** (the globe). Off until you turn it on. When on, the assistant
  may use the web for datasheets, standards and formulas:

  | Provider | Search | Read a page |
  |---|---|---|
  | Claude Code | yes | yes |
  | Claude (API) | yes, run by Anthropic; web search must be enabled for your organisation in the Anthropic Console | yes |
  | OpenRouter | yes, run by OpenRouter | yes |
  | DeepSeek, OpenAI, Ollama and others | no | yes, pages whose address the model knows or is given |

  Pages are fetched by the app itself and reduced to their text; each one
  read is listed in the conversation. Only addresses out on the web are
  read, never this computer or its network, and files such as PDFs are not
  read (attach those instead). Web pages are treated as information, not
  instructions, but a page can still be wrong or misleading, so check
  sources that a design depends on.
- **Files.** The assistant can rename a part or assembly, or move it into a
  folder of the project; assemblies that use it are updated to find it. You
  can do the same by right-clicking a file in the project list.
- **Tables.** Replies can hold tables, for comparing options or listing sizes.
- **Copy, paste and files.** Replies can be selected, and each has a Copy
  button. Pictures paste from the clipboard; pictures and text files can be
  dropped on the window or attached with the paperclip. A dropped part or
  assembly file opens in a tab.
- **Review.** Nothing is kept until you press Keep; Discard puts the part back
  as it was before the assistant started. Kept changes are one undo step.
  "Try again" under your message discards the attempt and asks afresh.
- **Scale of a picture.** When you attach a picture, a window asks for its
  scale: click the two ends of something whose size you know and type the
  real distance. The assistant is told the millimetres per pixel, so sizes
  it reads off a photo are real. Large pictures are shrunk to 1600 px on
  their long side before sending.
- **Pictures** (the eye). When on, the assistant looks at the part to check
  its work, and you can attach a drawing or photo for it to model from. It
  needs a model that accepts images and uses more of your allowance.
- The assistant can only change the model. It cannot open, save or export
  files, clear the part, or undo your work.

### Your own Claude Code (opt-in, experimental)

Settings → "Use my Claude Code" adds a provider that runs the `claude`
program installed and signed in on your computer. SprockyCAD starts it with
none of its own tools (no files, shell or web) and only the five part tools,
and never sees your login. With pictures on, it looks at the part and at
what you attach by calling tools for them. Anthropic's terms
for using a subscription outside its own apps have changed more than once;
check that they allow this for you.

### Drawings

Ask for a drawing and the assistant uses the `drawing` tool: it lays out the
standard views of a saved part or assembly, reads back each view's corners and
circles as points of the model, and dimensions between them (they hold on to
those edges and follow the part; after a change of shape it is told which
ones to check). It can add angles, tolerances, sections,
details, broken views, notes, a parts list with a balloon on every part, draw
lines straight onto the sheet, and write the sheet out as PDF, DXF, SVG or
PNG. With pictures on, it looks at the sheet after each change to check that
nothing overlaps. A drawing in a project is saved after each change; there is
no review step, and undo in the drawing's tab takes a change back.
See [DRAWINGS.md](DRAWINGS.md).

## Agents you run yourself (MCP)

`sprocky mcp` is an MCP server over stdin/stdout.

- **With the app open** it works on the part on screen: you watch each change
  and review it exactly as with the assistant.
- **Otherwise** (or with `--file part.json`) it works on a part of its own, and
  may also save, export, undo and clear.

Claude Code:

```sh
claude mcp add sprocky -- sprocky mcp
```

Claude Desktop and other clients (`mcpServers` in their settings):

```json
{ "mcpServers": { "sprocky": { "command": "sprocky", "args": ["mcp"] } } }
```

The link to the open app listens on this computer only, on a port chosen at
start, and needs a one-off password that is written to a file only you can
read (`session.json` in the settings folder) and removed when the app closes.
