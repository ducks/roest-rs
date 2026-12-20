# roest-cli

Command implementation for the roest-rs executable.

Install the roest-rs package to obtain the roest command. This library owns
argument parsing, local credential management and command dispatch. Its run
entry point starts a Tokio runtime. For integration into other applications,
use roest-client or the neutral libraries directly.
