# Output of ROBOT

ROBOT 1.9.11 made each `.ofn` file from the `.obo` file of the same name:

```text
robot convert --check false --input <name>.obo --output <name>.ofn
```

`tests/robot.rs` compares them with what this crate reads. To add a document,
make its `.ofn` file with the same version and command.
