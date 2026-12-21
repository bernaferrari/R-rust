#![forbid(unsafe_code)]

use r_base::session::Session;

// Pinned GNU R bac58395. Cross both the 100-word TAOCP and 624-word MT
// boundaries, then resume the same state through sample.int and runif.
#[test]
fn uniform_kinds_round_trip() {
    Session::try_new().expect("initialize session").eval_script(r#"
check <- function(kind, n, initial, expected, ids, switched) {
    suppressWarnings(set.seed(2106L, kind))
    stopifnot(identical(RNGkind()[1],kind),length(.Random.seed)==n,
              identical(.Random.seed[1:3],initial))
    x <- runif(1251L)
    stopifnot(max(abs(x[c(1,100,101,625,1251)] - expected)) < 1e-15)
    saved <- .Random.seed
    stopifnot(identical(sample.int(65537L,6L),ids))
    next.draw <- runif(5)
    set.seed(2106L, "Mersenne-Twister")
    suppressWarnings(RNGkind(kind))
    stopifnot(abs(runif(1)-switched) < 1e-15)
    .Random.seed <<- saved
    stopifnot(identical(sample.int(65537L,6L),ids), identical(runif(5),next.draw))
}
check("Wichmann-Hill",4,c(110400L,22955L,12803L),
      c(0.32774865807419173,0.9050453681626281,0.2373987427774522,0.0652665845112228,0.24827695470192265),
      c(55487L,33703L,51472L,14951L,34968L,61790L),0.5834275748481547)
check("Marsaglia-Multicarry",3,c(110401L,-1476597751L,1163346998L),
      c(0.8893638979385986,0.5567525533392914,0.4566206772477879,0.34465415015459383,0.8229745805317009),
      c(59284L,3382L,32608L,35045L,32459L,11788L),0.5644003945785574)
check("Super-Duper",3,c(110402L,-1476597751L,1163346999L),
      c(0.8186462511817565,0.3158851483175263,0.7533267328406977,0.19673432554042297,0.7506098953892033),
      c(41708L,44293L,12526L,11820L,57813L,52751L),0.5566727091923058)
check("Mersenne-Twister",626,c(110403L,624L,1163346998L),
      c(0.23583349026739597,0.5761760715395212,0.6925971719902009,0.9514842240605503,0.38785336911678314),
      c(44245L,9657L,45718L,39356L,30456L,30648L),0.5507549394387752)
check("Knuth-TAOCP",102,c(110404L,1005206275L,493354296L),
      c(0.7211119122803215,0.8447837280109528,0.8809534702450041,0.7033616481348876,0.6509504010900858),
      c(54432L,16523L,29920L,56174L,12548L,29436L),0.8959901519119744)
check("Knuth-TAOCP-2002",102,c(110406L,572063400L,966779465L),
      c(0.931559632532299,0.41580620314925926,0.17497577425092467,0.36522918101400154,0.552982369437814),
      c(43405L,17035L,16168L,9237L,35594L,50185L),0.12873839866369968)
check("L'Ecuyer-CMRG",7,c(110407L,-1476597751L,1163346998L),
      c(0.6504028696296265,0.3580135026636554,0.08400487631396723,0.6166869071942933,0.0631333114886025),
      c(26589L,43468L,6679L,53291L,19145L,23771L),0.9563892679123599)
"#).unwrap();
}

#[test]
fn invalid_kinds_and_truncated_state() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(expr) tryCatch(expr,error=function(e)conditionMessage(e))
stopifnot(identical(err(set.seed(1,"Knuth")), "'Knuth' is not a valid abbreviation of an RNG"),
          identical(err(RNGkind("user-supplied")), "'user_unif_rand' not in load table"))
.Random.seed <- c(110407L,1L)
stopifnot(identical(err(runif(1)), "'.Random.seed' has wrong length"))
"#,
        )
        .unwrap();
}

// Pinned GNU R bac58395. Include odd-sized requests and nested normal
// draws in distributions that consume both uniform and normal values.
#[test]
fn normal_kinds_and_distribution_continuity() {
    Session::try_new().expect("initialize session").eval_script(r#"
check <- function(kind, header, expected, state) {
    set.seed(-71L,"L'Ecuyer-CMRG")
    suppressWarnings(RNGkind(normal.kind=kind))
    stopifnot(identical(RNGkind()[2],kind),.Random.seed[1]==header)
    x <- c(rnorm(1),rnorm(6),rlnorm(1),rgamma(1,3),rt(1,7),runif(1))
    stopifnot(max(abs(x-expected)) < 1e-12, identical(.Random.seed[-1],state))
}
check("Buggy Kinderman-Ramage",110007,
      c(0.5496444743844265,-1.8525215853604013,0.9269577644204418,-1.0725654127991342,-1.8471732002972043,-1.2239345143566847,-1.3647681230582456,4.526878015195282,2.4861407594093863,0.8696372904733615,0.5807931343570752),
      c(-332857173L,-338946277L,1611811393L,1616457682L,-299923993L,-882676213L))
check("Ahrens-Dieter",110107,
      c(0.9120211411523195,-1.0493525868390683,0.0252214862828217,0.3036647706893502,-0.26952359264560544,-0.5220559881328948,0.9107717984759687,1.3630328872782114,3.013001452252679,3.1698854074153475,0.467218922260575),
      c(-268335292L,-31322983L,727130086L,462794395L,1073206339L,-1279560017L))
check("Box-Muller",110207,
      c(-0.2702214543340554,0.45600091078341454,1.9752981105516156,0.3216234627415955,-0.5906032026379464,-0.5678979973644306,-1.012659266505408,5.564857398711096,6.531430364629471,1.7900979214311221,0.10081288450608962),
      c(-1127037317L,1496992946L,982387707L,-1162073540L,-386198746L,549399686L))
check("Inversion",110407,
      c(-0.4257626406939883,-1.948315497244566,0.3104251449662737,-0.42661204065834046,-1.0933811148493988,-2.401791160025046,-1.2769333794804052,2.594150999565771,2.371623103016668,-0.13221731244662538,0.5807931343570752),
      c(-332857173L,-338946277L,1611811393L,1616457682L,-299923993L,-882676213L))
check("Kinderman-Ramage",110507,
      c(0.549644474386194,-1.8525215853602661,0.9269577644237218,-1.0725654127973683,-1.8471732002964811,-1.2239345143566414,-1.364768123057714,4.526878015215096,2.4861407594132725,0.8696372904757894,0.5807931343570752),
      c(-332857173L,-338946277L,1611811393L,1616457682L,-299923993L,-882676213L))
"#).unwrap();
}

#[test]
fn box_muller_spare_and_normal_errors() {
    Session::try_new().expect("initialize session").eval_script(r#"
set.seed(9L,normal.kind="Box-Muller")
x <- rnorm(4)
set.seed(9L)
stopifnot(identical(rnorm(1),x[1]))
saved <- .Random.seed
stopifnot(identical(rnorm(1),x[2]),identical(.Random.seed,saved))
set.seed(9L)
invisible(rnorm(1))
RNGkind(normal.kind="Box-Muller")
stopifnot(identical(rnorm(1),x[3]))
set.seed(9L)
stopifnot(identical(rnorm(4),x))
err <- function(expr) tryCatch(expr,error=function(e)conditionMessage(e))
stopifnot(identical(err(set.seed(1,normal.kind="Buggy")), "buggy version of Kinderman-Ramage generator is not allowed"),
          identical(err(RNGkind(normal.kind="user-supplied")), "'user_norm_rand' not in load table"),
          identical(err(set.seed(1,normal.kind="xx")), "'NA' is not a valid choice"))
"#).unwrap();
}
