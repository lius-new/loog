terraform {
  required_version = ">= 1.5.0"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 5.0"
    }
  }
}

provider "aws" {
  region = var.region
  default_tags {
    tags = { Project = "inventory", Environment = var.environment }
  }
}

variable "region" {
  type    = string
  default = "us-east-1"
}
variable "environment" {
  type = string
  validation {
    condition     = contains(["dev", "staging", "prod"], var.environment)
    error_message = "Environment must be dev, staging or prod."
  }
}
variable "workers" {
  type = map(object({ image = string, memory = number, cpu = number, desired = optional(number, 1) }))
  default = {
    catalog = { image = "gateway:catalog", memory = 512, cpu = 256 }
    report  = { image = "gateway:report", memory = 1024, cpu = 512, desired = 2 }
  }
  validation {
    condition     = alltrue([for worker in values(var.workers) : worker.cpu > 0 && worker.memory >= 512])
    error_message = "Workers must have positive CPU and at least 512 MB of memory."
  }
}
variable "subnets" { type = list(string) }
variable "execution_role_arn" { type = string }

locals {
  name_prefix = "inventory-${var.environment}"
  enabled     = { for name, spec in var.workers : name => spec if spec.desired > 0 }
  log_groups  = { for name in keys(local.enabled) : name => "/ecs/${local.name_prefix}/${name}" }
}

resource "aws_ecs_cluster" "inventory" {
  name = local.name_prefix
  setting {
    name  = "containerInsights"
    value = var.environment == "prod" ? "enabled" : "disabled"
  }
}

resource "aws_cloudwatch_log_group" "worker" {
  for_each          = local.log_groups
  name              = each.value
  retention_in_days = var.environment == "prod" ? 30 : 7
}

resource "aws_ecs_task_definition" "worker" {
  for_each                 = local.enabled
  family                   = "${local.name_prefix}-${each.key}"
  cpu                      = each.value.cpu
  memory                   = each.value.memory
  network_mode             = "awsvpc"
  requires_compatibilities = ["FARGATE"]
  execution_role_arn       = var.execution_role_arn

  container_definitions = jsonencode([{
    name      = each.key
    image     = each.value.image
    essential = true
    environment = [for key, value in { ENVIRONMENT = var.environment, LOG_STYLE = "json" } : {
      name  = key
      value = value
    }]
    logConfiguration = {
      logDriver = "awslogs"
      options = {
        awslogs-group         = aws_cloudwatch_log_group.worker[each.key].name
        awslogs-region        = var.region
        awslogs-stream-prefix = "jobs"
      }
    }
  }])
  lifecycle { create_before_destroy = true }
}

resource "aws_ecs_service" "worker" {
  for_each        = local.enabled
  name            = each.key
  cluster         = aws_ecs_cluster.inventory.id
  task_definition = aws_ecs_task_definition.worker[each.key].arn
  desired_count   = each.value.desired
  launch_type     = "FARGATE"

  network_configuration {
    subnets          = var.subnets
    assign_public_ip = false
  }
  deployment_circuit_breaker {
    enable   = true
    rollback = true
  }
}

output "worker_arns" {
  value = { for name, service in aws_ecs_service.worker : name => service.id }
}

output "deployment_notes" {
  value = <<-TEXT
    Inventory environment: ${var.environment}
    Active workers: ${join(", ", keys(local.enabled))}
  TEXT
}
