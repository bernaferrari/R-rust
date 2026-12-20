// Shared by the native GNU R and Chromium webR comparisons.
const flags = process.argv.slice(2)
let setup = `
  j <- as.double(seq_len(100000))
  x <- ((j * j + 31 * j) %% 65537) / 32768 - 1
  A <- matrix(x[1:36864], nrow = 192)
  B <- matrix(x[36865:73728], nrow = 192)
  S <- crossprod(A) + diag(192)
  b <- x[1:192]
  predictor <- x[1:1000]
  response <- 3 + 2 * predictor + x[1001:2000]
  X <- cbind(1, predictor)
  U <- matrix(x[1:16000], ncol = 16)
  "ready"
`
const cases = [
  ["x * x + 2 * x + 1", 12],
  ["coef(lm(response ~ predictor))", 5],
  ["A %*% B", 4],
  ["crossprod(A)", 6],
  ["solve(S, b)", 4],
]

if (flags.includes("--extended")) {
  cases.push(
    ["unique(x)", 1],
    ["order(x)", 3],
    ["sort(x)", 3],
    ["quantile(x)", 3],
    ["lm.fit(X, response)$coefficients", 5],
    ["qr(U)$qr", 3],
    ["dist(U)", 1],
    ["solve(S, b, tol = 0)", 4],
    ["eigen(S, symmetric = TRUE, only.values = TRUE)$values", 1],
    ["fitted(loess(response ~ predictor))", 1]
  )
}

// Keep the default workload unchanged. Prepare the frame once, outside
// the measured fits, and exercise both numeric and general formula paths.
if (flags.includes("--models")) {
  setup += `
    x2 <- x[3001:4000]
    x3 <- x[4001:5000]
    df <- data.frame(response, predictor, group = factor(rep(c("a","b"), 500)))
    "ready"
  `
  cases.push(
    ["coef(lm(response ~ predictor, data = df))", 5],
    ["coef(lm(response ~ predictor + x2 + x3))", 5],
    ["coef(lm(response ~ group + predictor, data = df))", 3],
    ["coef(lm(response ~ log(predictor + 2)))", 4],
    ["coef(lm(response ~ predictor, weights = predictor + 2))", 4]
  )
}

// Work with common R objects, identical in each worker. Construct the
// inputs once so every timing measures the operation named in its row.
if (flags.includes("--workloads")) {
  setup += `
    numbers <- x[1:10000]
    ids <- seq_len(1000)
    key <- ids %% 20L
    groups <- factor(key)
    records <- data.frame(id=ids, key=key, value=predictor)
    lookup <- data.frame(key=0:19, weight=seq_len(20))
    text <- paste0("sample_", key, "_", ids)
    csv <- paste(c("id,key", paste(ids, key, sep=",")), collapse="\\n")
    flags <- as.integer(response > 3)
    recordsNew <- data.frame(predictor = predictor + 0.25)
    model <- lm(response ~ predictor)
    baseLoop <- function(z) {
      total <- 0
      for (a in z) total <- total + a * a
      total
    }
    "ready"
  `
  cases.push(
    ["sum(x)", 12],
    ["mean(x)", 12],
    ["sd(x)", 8],
    ["median(numbers)", 4],
    ["cor(U)", 3],
    ["cumsum(x)", 6],
    ["sqrt(abs(x))", 6],
    ["log1p(abs(x))", 4],
    ["ifelse(numbers > 0, numbers, 0)", 3],
    ["numbers[numbers > 0]", 5],
    ["match(numbers, numbers)", 2],
    ["duplicated(numbers)", 3],
    ["table(groups)", 3],
    ["tapply(predictor, groups, mean)", 2],
    ["rowsum(predictor, key)", 3],
    ["records[records$key < 5, ]$value", 4],
    ["aggregate(value ~ key, records, mean)$value", 1],
    ["merge(records, lookup, by = 'key')$weight", 1],
    ["read.csv(text = csv)$key", 1],
    ["grepl('^sample_1[0-9]_', text)", 3],
    ["nchar(gsub('[0-9]+', 'X', text))", 2],
    ["lengths(strsplit(text, '_', fixed = TRUE))", 2],
    ["as.integer(factor(text))", 2],
    ["baseLoop(predictor)", 2],
    ["vapply(abs(predictor), sqrt, 0.0)", 2],
    ["apply(U, 2, mean)", 2],
    ["colMeans(U)", 6],
    ["rowSums(U)", 6],
    ["chol(S)", 2],
    ["svd(U, nu = 0, nv = 0)$d", 1],
    ["Mod(fft(x[1:8192]))", 3],
    ["predict(model, newdata = recordsNew)", 3],
    ["coef(glm(flags ~ predictor, family = binomial()))", 1],
    ["coef(lm(response ~ predictor, subset = predictor > 0))", 2],
    ["dnorm(numbers)", 3],
    ["pnorm(numbers)", 3],
    ["unname(t.test(predictor)$statistic)", 2]
  )
}

if (flags.includes("--data")) {
  setup += `
    grid <- seq(-1, 1, length.out = 501)
    breaks <- seq(1, 100000, by = 10)
    big <- data.frame(id = j, x = x)
    newRows <- data.frame(predictor = predictor + 0.25)
    fit <- lm(response ~ predictor)
    "ready"
  `
  cases.push(
    ["findInterval(x, grid)", 3],
    ["findInterval(j, breaks)", 4],
    ["rank(x)", 3],
    ["rank(as.integer(x * 250), ties.method = 'max')", 4],
    ["which(x > 0)", 6],
    ["big[1:100, , drop = FALSE]$x", 10],
    ["predict(fit, newdata = newRows[1:100, , drop = FALSE])", 8],
    [
      "fitted(loess(response ~ predictor, control = loess.control(statistics = 'none')))",
      5,
    ],
    ["scale(U)", 4],
    ["sweep(U, 2, colMeans(U))", 5],
    ["aperm(U)", 4],
    ["aperm(array(x, c(100, 50, 20)), c(3, 1, 2))", 3],
    ["as.integer(cut(x[1:10000], breaks = 20))", 4],
    ["approx(predictor, response, xout = grid, rule = 2)$y", 3],
    ["as.numeric(determinant(S)$modulus)", 2]
  )
}

// Include both contiguous and strided matrix writes, integer grouping,
// short slices of a large vector, and full-length numeric scans.
if (flags.includes("--vectors")) {
  setup += `
    codes <- as.integer((x + 1) * 49) + 1L
    "ready"
  `
  cases.push(
    ["cbind(x, x)", 2],
    ["rbind(x, x)", 2],
    ["as.numeric(table(codes))", 2],
    ["match(codes, 1:100)", 4],
    ["x[-(1:100)]", 5],
    ["head(x, 100)", 50],
    ["tail(x, 100)", 50],
    ["abs(x)", 6],
    ["cummin(x)", 4],
    ["cummax(x)", 4],
    ["cumprod(1 + 0.00001 * x)", 4]
  )
}

export { cases, setup }
