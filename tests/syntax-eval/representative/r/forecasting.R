# Build a weekly demand forecast from irregular inventory observations.
# Unicode labels are retained for the generated dashboard.
DEFAULT_WINDOW <- 12L
REPORT_LOCALE <- "库存分析"

validate_sales <- function(data) {
  expected <- c("depot", "sku", "date", "units")
  absent <- setdiff(expected, names(data))
  if (length(absent) != 0L) {
    stop(sprintf("Missing columns: %s", paste(absent, collapse = ", ")))
  }
  data$date <- as.Date(data$date)
  data$units <- as.numeric(data$units)
  data <- data[!is.na(data$date) & is.finite(data$units), , drop = FALSE]
  if (any(data$units < 0)) warning("Corrections are included in the input")
  data[order(data$depot, data$sku, data$date), , drop = FALSE]
}

week_start <- function(value) {
  value - (as.integer(format(value, "%u")) - 1L)
}

weekly_totals <- function(data) {
  data <- validate_sales(data)
  data$week <- week_start(data$date)
  result <- aggregate(units ~ depot + sku + week, data = data, FUN = sum)
  result$week <- as.Date(result$week)
  result
}

fill_weeks <- function(group) {
  calendar <- seq.Date(min(group$week), max(group$week), by = "week")
  indexed <- match(calendar, group$week)
  volume <- group$units[indexed]
  volume[is.na(volume)] <- 0
  data.frame(
    depot = group$depot[[1]],
    sku = group$sku[[1]],
    week = calendar,
    units = volume,
    stringsAsFactors = FALSE
  )
}

moving_average <- function(series, window = DEFAULT_WINDOW) {
  if (window < 1 || length(series) < 1L) stop("Invalid smoothing window")
  result <- numeric(length(series))
  for (i in seq_along(series)) {
    lower <- max(1L, i - window + 1L)
    result[[i]] <- mean(series[lower:i], na.rm = TRUE)
  }
  result
}

choose_model <- function(x) {
  n <- length(x)
  if (n < 4L || sum(x) == 0) {
    return(list(kind = "mean", value = mean(x), residuals = x - mean(x)))
  }
  time <- seq_len(n)
  fitted <- lm(x ~ time)
  residuals <- residuals(fitted)
  list(kind = "trend", model = fitted, residuals = residuals)
}

predict_group <- function(group, horizon = 5L) {
  group <- fill_weeks(group)
  series <- tail(group$units, DEFAULT_WINDOW * 2L)
  model <- choose_model(series)
  n <- length(series)
  future <- seq.int(n + 1L, length.out = horizon)
  prediction <- switch(model$kind,
    mean = rep(model$value, horizon),
    trend = as.numeric(predict(model$model, newdata = data.frame(time = future))),
    stop("Unknown forecast model")
  )
  error <- if (length(model$residuals) > 1) sd(model$residuals) else 0
  data.frame(
    depot = group$depot[[1]], sku = group$sku[[1]],
    week = tail(group$week, n = 1) + 7L * seq_len(horizon),
    forecast = pmax(prediction, 0),
    low = pmax(prediction - 1.96 * error, 0),
    high = pmax(prediction + 1.96 * error, 0),
    model = model$kind
  )
}

forecast_inventory <- function(data, horizon = 5L) {
  totals <- weekly_totals(data)
  batches <- split(totals, list(totals$depot, totals$sku), drop = TRUE)
  out <- lapply(batches, predict_group, horizon = horizon)
  predictions <- do.call(rbind, out)
  rownames(predictions) <- NULL
  predictions[order(predictions$week, predictions$sku), ]
}

write_artifacts <- function(data, output_directory = tempdir()) {
  dir.create(output_directory, recursive = TRUE, showWarnings = FALSE)
  predictions <- forecast_inventory(data)
  write.csv(predictions, file.path(output_directory, "forecast.csv"), row.names = FALSE)
  metrics <- aggregate(forecast ~ sku, data = predictions, FUN = mean)
  metrics$label <- sprintf("%s (%0.1f)", metrics$sku, metrics$forecast)
  png(file.path(output_directory, "demand.png"), width = 900L, height = 420L)
  on.exit(dev.off(), add = TRUE)
  par(mar = c(7, 4, 3, 1))
  barplot(metrics$forecast, names.arg = metrics$label, las = 2, col = "#2563eb",
          main = REPORT_LOCALE, ylab = "Average weekly units")
  invisible(predictions)
}

example_data <- function() {
  frame <- expand.grid(
    depot = c("North", "South"),
    sku = c("BOX-001", "BOX-002", "CRATE-001"),
    date = seq.Date(as.Date("2025-01-01"), by = "day", length.out = 90)
  )
  index <- seq_len(nrow(frame))
  frame$units <- 3L + (index %% 7L) + as.numeric(frame$sku == "CRATE-001") * 4L
  frame
}

if (sys.nframe() == 0L) {
  predictions <- write_artifacts(example_data())
  print(head(predictions, n = 8L))
}
