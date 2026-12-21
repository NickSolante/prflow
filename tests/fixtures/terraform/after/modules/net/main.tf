variable "region" {
  type = string
}

resource "aws_vpc" "main" {
  cidr_block = "10.1.0.0/16"
  tags       = { region = var.region }
}
