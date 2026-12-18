# Data quality checks for operations reports. Rules produce structured results
# and apply S3 methods for concise console output.

new_check <- function(name, predicate, severity = c("error", "warning")) {
  severity <- match.arg(severity)
  if (!is.function(predicate)) stop("predicate must be a function")
  structure(list(name = name, test = predicate, severity = severity), class = "data_check")
}

check_columns <- function(columns) {
  force(columns)
  new_check("required-columns", function(data) {
    missing <- setdiff(columns, names(data))
    list(ok = length(missing) == 0L, detail = paste(missing, collapse = ", "))
  })
}

check_unique <- function(column) {
  force(column)
  new_check(paste0("unique-", column), function(data) {
    if (!column %in% names(data)) return(list(ok = FALSE, detail = "Column missing"))
    duplicates <- duplicated(data[[column]])
    list(ok = !any(duplicates), detail = sprintf("%d duplicates", sum(duplicates)))
  })
}

check_range <- function(column, minimum, maximum) {
  force(column)
  force(minimum)
  force(maximum)
  new_check(paste0("range-", column), function(data) {
    values <- data[[column]]
    invalid <- is.na(values) | values < minimum | values > maximum
    list(ok = !any(invalid), detail = sprintf("%d values outside [%s, %s]", sum(invalid), minimum, maximum))
  }, severity = "warning")
}

validate <- function(data, rules) {
  evaluations <- lapply(rules, function(rule) {
    result <- tryCatch(rule$test(data), error = function(condition) {
      list(ok = FALSE, detail = conditionMessage(condition))
    })
    data.frame(name = rule$name, passed = isTRUE(result$ok), severity = rule$severity,
               detail = result$detail, stringsAsFactors = FALSE)
  })
  output <- do.call(rbind, evaluations)
  structure(output, class = c("validation_result", "data.frame"))
}

print.validation_result <- function(x, ...) {
  status <- ifelse(x$passed, "PASS", toupper(x$severity))
  text <- sprintf("%-8s  %-24s  %s", status, x$name, x$detail)
  cat(paste(text, collapse = "\n"), "\n", sep = "")
  invisible(x)
}

assert_no_errors <- function(result) {
  failed <- !result$passed & result$severity == "error"
  if (any(failed)) {
    stop(sprintf("Validation rejected: %s", paste(result$name[failed], collapse = ", ")))
  }
  invisible(result)
}

sample_data <- data.frame(
  id = c("A-100", "A-101", "A-102"),
  owner = c("Renée", "Lin", "Marta"),
  total = c(16.5, 20, 101.75),
  department = c("north", "south", "north")
)

rules <- list(
  check_columns(c("id", "owner", "total")),
  check_unique("id"),
  check_range("total", 0, 100)
)

if (sys.nframe() == 0L) {
  result <- validate(sample_data, rules)
  print(result)
  assert_no_errors(result)
}
