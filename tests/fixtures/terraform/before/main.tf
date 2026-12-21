variable "region" {
  default = "ap-southeast-2"
}

locals {
  name = "shop-${var.region}"
  tags = { team = "web" }
}

resource "aws_s3_bucket" "logs" {
  bucket = local.name
  tags   = local.tags
}

data "aws_iam_policy_document" "logs" {
  statement {
    actions   = ["s3:GetObject"]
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

output "bucket" {
  value = aws_s3_bucket.logs.bucket
}
