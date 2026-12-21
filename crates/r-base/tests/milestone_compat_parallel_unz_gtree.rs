#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn base_s3_methods_and_grid_gtree_work() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
# 10 newly exported base S3 methods are callable directly and via getS3method
for (nm in c("$<-.data.frame", "[.factor", "[[.factor", "[<-.Date",
             "Ops.Date", "+.Date", "-.Date", "Ops.difftime", "*.difftime", "/.difftime")) {
    stopifnot(exists(nm, envir = baseenv(), inherits = FALSE))
    stopifnot(is.function(get(nm, envir = baseenv())))
}

df <- data.frame(a = 1:3)
df$b <- 10L
stopifnot(identical(df$b, c(10L, 10L, 10L)))
df$b <- NULL
stopifnot(identical(names(df), "a"))

f <- factor(c("a", "b", "a"), levels = c("a", "b", "c"))
stopifnot(identical(levels(f[1:2, drop = TRUE]), c("a", "b")))
stopifnot(identical(f[[2L]], factor("b", levels = c("a", "b", "c"))))

d <- as.Date(c("2020-01-01", "2020-01-02"))
d[2L] <- "2020-01-10"
stopifnot(identical(d, as.Date(c("2020-01-01", "2020-01-10"))))
stopifnot(identical(d[2L] - d[1L], as.difftime(9, units = "days")))

# grid::gTree is exported and supports childrenvp + inherited gp
library(grid)
stopifnot(exists("gTree", envir = asNamespace("grid")))
gt <- gTree(
    name = "root",
    gp = gpar(col = "red"),
    childrenvp = viewport(width = 0.8, height = 0.8),
    children = gList(rectGrob(name = "box"), textGrob("hi", name = "lbl"))
)
stopifnot(inherits(gt, "gTree"), identical(childNames(gt), c("box", "lbl")))
tf <- tempfile(fileext = ".svg")
svg(tf)
grid.newpage()
grid.draw(gt)
dev.off()
svg_txt <- paste(readLines(tf), collapse = "\n")
stopifnot(grepl("rect", svg_txt), grepl("hi", svg_txt))
unlink(tf)
"#,
        )
        .unwrap();
}

#[test]
fn parallel_package_exports_and_lecuyer_streams_match_gnu_r() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(parallel)
stopifnot(length(ls("package:parallel", all.names = TRUE)) == 38L)
stopifnot(is.integer(detectCores()), detectCores() >= 1L)

# Exact GNU R 4.7.0 L'Ecuyer-CMRG nextRNGStream & nextRNGSubStream vectors
set.seed(42, "L'Ecuyer-CMRG")
s0 <- .Random.seed
stopifnot(identical(s0, c(110407L, -2133391687L, 507561766L, 1260545903L,
                          1362917092L, -1772566379L, -1344458670L)))
s1 <- nextRNGStream(s0)
stopifnot(identical(s1, c(110407L, -94575036L, -24861725L, 357812871L,
                          346211554L, -1301022835L, 440649733L)))
s2 <- nextRNGStream(s1)
stopifnot(identical(s2, c(110407L, -358246211L, -1411857254L, -488221791L,
                          1069515918L, -1720689715L, 1070199760L)))
sub1 <- nextRNGSubStream(s0)
stopifnot(identical(sub1, c(110407L, -1871565002L, 1968597656L, -505666782L,
                            1055078269L, 658163990L, 1090264187L)))
sub2 <- nextRNGSubStream(sub1)
stopifnot(identical(sub2, c(110407L, -122323274L, 442418215L, -314150398L,
                            -1994370242L, -1572376734L, -1226578877L)))

# Multicore family
stopifnot(identical(mclapply(1:4, function(x) x * x, mc.cores = 2L), as.list(c(1L, 4L, 9L, 16L))))
stopifnot(identical(mcmapply(`+`, 1:3, 10:12, mc.cores = 2L), c(11L, 13L, 15L)))
stopifnot(identical(mcMap(`+`, 1:2, 3:4), list(4L, 6L)))
stopifnot(identical(pvec(1:4, sqrt, mc.cores = 2L), sqrt(1:4)))
j1 <- mcparallel(10L + 5L, name = "sum")
j2 <- mcparallel(20L * 2L)
col <- mccollect(list(j1, j2))
stopifnot(identical(col[["sum"]], 15L), identical(col[[2L]], 40L))

# Cluster family
cl <- makeCluster(2L)
setDefaultCluster(cl)
stopifnot(identical(getDefaultCluster(), cl))
k <- 7L
clusterExport(cl, "k", envir = environment())
stopifnot(identical(clusterEvalQ(cl, k + 1L), list(8L, 8L)))
stopifnot(identical(parLapply(cl, 1:4, function(x) x + k), list(8L, 9L, 10L, 11L)))
stopifnot(identical(parSapply(cl, 1:3, function(x) x * 2L), c(2L, 4L, 6L)))
m <- matrix(1:6, nrow = 2L)
stopifnot(identical(parApply(cl, m, 1L, sum), c(9L, 12L)))
stopifnot(identical(parRapply(cl, m, sum), c(9L, 12L)))
stopifnot(identical(parCapply(cl, m, sum), c(3L, 7L, 11L)))
stopifnot(identical(clusterMap(cl, `+`, 1:3, 4:6, SIMPLIFY = TRUE), c(5L, 7L, 9L)))
clusterSetRNGStream(cl, 123L)
draws <- clusterEvalQ(cl, runif(2L))
stopifnot(length(draws) == 2L, !identical(draws[[1L]], draws[[2L]]))
sendData(cl[[1L]], "ping")
stopifnot(identical(recvOneData(cl), list(node = 1L, value = "ping")))
stopCluster(cl)
"#,
        )
        .unwrap();
}

#[test]
fn unz_reads_stored_zip_member() {
    // Minimal valid uncompressed (method 0) ZIP archive containing "hello.txt" -> "hello\nworld\n"
    let zip_path = std::env::temp_dir().join(format!("rport_unz_test_{}.zip", std::process::id()));
    let name = b"hello.txt";
    let payload = b"hello\nworld\n";
    let mut crc: u32 = 0xffff_ffff;
    for &b in payload {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc = !crc;
    let mut z = Vec::new();
    // Local file header
    z.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    z.extend_from_slice(&20u16.to_le_bytes()); // version
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&0u16.to_le_bytes()); // method = stored
    z.extend_from_slice(&0u16.to_le_bytes()); // mod time
    z.extend_from_slice(&0u16.to_le_bytes()); // mod date
    z.extend_from_slice(&crc.to_le_bytes());
    z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z.extend_from_slice(&(name.len() as u16).to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes()); // extra len
    z.extend_from_slice(name);
    z.extend_from_slice(payload);
    let cd_offset = z.len() as u32;
    // Central directory header
    z.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    z.extend_from_slice(&20u16.to_le_bytes());
    z.extend_from_slice(&20u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&crc.to_le_bytes());
    z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    z.extend_from_slice(&(name.len() as u16).to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u32.to_le_bytes());
    z.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    z.extend_from_slice(name);
    let cd_size = z.len() as u32 - cd_offset;
    // End of central directory
    z.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&1u16.to_le_bytes());
    z.extend_from_slice(&cd_size.to_le_bytes());
    z.extend_from_slice(&cd_offset.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    std::fs::write(&zip_path, z).unwrap();

    let script = format!(
        r#"
z <- {:?}
con <- unz(z, "hello.txt")
stopifnot(inherits(con, "unz"), !isOpen(con))
lines <- readLines(con)
close(con)
stopifnot(identical(lines, c("hello", "world")))
con2 <- unz(z, "hello.txt", "rb")
stopifnot(isOpen(con2))
raw_bytes <- readBin(con2, "raw", n = 100L)
close(con2)
stopifnot(identical(rawToChar(raw_bytes), "hello\nworld\n"))
"#,
        zip_path.to_str().unwrap()
    );
    Session::try_new()
        .expect("initialize session")
        .eval_script(&script)
        .unwrap();
    let _ = std::fs::remove_file(&zip_path);
}
