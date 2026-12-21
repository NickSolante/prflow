variable "region" {
  default = "ap-southeast-2"
}

variable "env" {
  default = "prod"
}

locals {
  name = "shop-${var.env}-${var.region}"
  tags = { team = "web" }
}

resource "aws_s3_bucket" "logs" {
  bucket = local.name
  tags   = local.tags
}

data "aws_iam_policy_document" "logs" {
  statement {
    actions   = ["s3:GetObject", "s3:ListBucket"]
    resources = ["${aws_s3_bucket.logs.arn}/*"]
  }
}

resource "aws_s3_bucket_policy" "logs" {
  bucket = aws_s3_bucket.logs.id
  policy = data.aws_iam_policy_document.logs.json
}

module "net" {
  source = "./modules/net"
  region = var.region
}
