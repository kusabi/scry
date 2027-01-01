# Table: `.CT` files

Knows nothing of processes.

- Decided by the human: tables are `.CT` files, both ways. Nothing of our own goes into them, and nothing that was in them is lost.
- What we do not know or did not change is written back byte for byte.
- What Scry wants to remember about a table, such as its program, is kept beside it in the data folder.
- Types are the file's structures, functions its header comments, and globals the entries of a group `Globals`, with their type in the comment at their address (`Player*`, or `Unknown*`). That is all the file has a place for.
