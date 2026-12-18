region      = "us-east-1"
environment = "staging"
subnets = [
  "subnet-00000000000000001",
  "subnet-00000000000000002",
]
execution_role_arn = "arn:aws:iam::000000000000:role/example-inventory"

workers = {
  catalog = {
    image   = "example.invalid/catalog:staging"
    cpu     = 256
    memory  = 512
    desired = 2
  }
  report = {
    image   = "example.invalid/report:staging"
    cpu     = 512
    memory  = 1024
    desired = 1
  }
  importer = {
    image   = "example.invalid/importer:staging"
    cpu     = 1024
    memory  = 2048
    desired = 0 # Enabled manually for batch imports.
  }
}
