# The compiler shares the session's portable evaluator and call dispatcher.
cmpfun <- function(f, options = NULL) {
    if (!is.function(f)) stop("cannot compile a non-function")
    .Internal(rportCompileFunction(f, getCompilerOption("optimize", options)))
}

compile <- function(e, env = .GlobalEnv, options = NULL, srcref = NULL) {
    if (!is.environment(env)) stop("argument is not an environment")
    if (identical(env, emptyenv())) stop("the empty environment has no parent")
    .Internal(rportCompileExpression(e, getCompilerOption("optimize", options), env, srcref))
}

cmpprim <- function(f, options = NULL) {
    f
}

compilePKGS <- function(enable) .Internal(compilePKGS(as.logical(enable)))

# Compiler policy belongs to this session. Keep updates private until all
# names and the interaction between JIT and optimization have been checked.
compilerOptions <- new.env(parent = emptyenv())
compilerOptions$optimize <- 2
compilerOptions$suppressAll <- TRUE
compilerOptions$suppressNoSuperAssignVar <- FALSE
compilerOptions$suppressUndefined <- c(".Generic", ".Method", ".Random.seed", ".self")

getCompilerOption <- function(name, options = NULL) {
    if (name %in% names(options)) options[[name]]
    else get(name, envir = compilerOptions, inherits = FALSE)
}

checkCompilerOptions <- function(jitEnabled, options = NULL) {
    optimize <- getCompilerOption("optimize", options)
    if (jitEnabled > 2 && optimize < 2)
        stop(sprintf("invalid compiler options: optimize(==%d)<2 and jitEnabled(==%d)>2",
                     optimize, jitEnabled))
    TRUE
}

enableJIT <- function(level) {
    level <- as.integer(level)
    if (length(level) && isTRUE(level[1L] >= 0L))
        checkCompilerOptions(level[1L])
    .Internal(enableJIT(level))
}

setCompilerOptions <- function(...) {
    changes <- list(...)
    for (key in names(changes))
        if (!exists(key, envir = compilerOptions, inherits = FALSE))
            stop(sprintf("'%s' is not a valid compiler option", key))
    previous <- list()
    pending <- list()
    for (key in names(changes)) {
        value <- changes[[key]]
        if (key == "optimize") {
            value <- as.integer(value)
            accept <- length(value) == 1L && value >= 0L && value <= 3L
        } else if (key == "suppressNoSuperAssignVar") {
            accept <- isTRUE(value) || isFALSE(value)
        } else {
            accept <- identical(value, TRUE) || identical(value, FALSE) ||
                (key == "suppressUndefined" && is.character(value))
        }
        if (accept) {
            previous <- c(previous, structure(list(getCompilerOption(key)), names = key))
            pending[[key]] <- value
        }
    }
    checkCompilerOptions(enableJIT(-1L), pending)
    for (key in names(pending)) assign(key, pending[[key]], envir = compilerOptions)
    invisible(previous)
}


##
## Opcode constants
##

Opcodes.argc <- list(
BCMISMATCH.OP = 0,
RETURN.OP = 0,
GOTO.OP = 1,
BRIFNOT.OP = 2,
POP.OP = 0,
DUP.OP = 0,
PRINTVALUE.OP = 0,
STARTLOOPCNTXT.OP = 2,
ENDLOOPCNTXT.OP = 1,
DOLOOPNEXT.OP = 0,
DOLOOPBREAK.OP = 0,
STARTFOR.OP = 3,
STEPFOR.OP = 1,
ENDFOR.OP = 0,
SETLOOPVAL.OP = 0,
INVISIBLE.OP = 0,
LDCONST.OP = 1,
LDNULL.OP = 0,
LDTRUE.OP = 0,
LDFALSE.OP = 0,
GETVAR.OP = 1,
DDVAL.OP = 1,
SETVAR.OP = 1,
GETFUN.OP = 1,
GETGLOBFUN.OP = 1,
GETSYMFUN.OP = 1,
GETBUILTIN.OP = 1,
GETINTLBUILTIN.OP = 1,
CHECKFUN.OP = 0,
MAKEPROM.OP = 1,
DOMISSING.OP = 0,
SETTAG.OP = 1,
DODOTS.OP = 0,
PUSHARG.OP = 0,
PUSHCONSTARG.OP = 1,
PUSHNULLARG.OP = 0,
PUSHTRUEARG.OP = 0,
PUSHFALSEARG.OP = 0,
CALL.OP = 1,
CALLBUILTIN.OP = 1,
CALLSPECIAL.OP = 1,
MAKECLOSURE.OP = 1,
UMINUS.OP = 1,
UPLUS.OP = 1,
ADD.OP = 1,
SUB.OP = 1,
MUL.OP = 1,
DIV.OP = 1,
EXPT.OP = 1,
SQRT.OP = 1,
EXP.OP = 1,
EQ.OP = 1,
NE.OP = 1,
LT.OP = 1,
LE.OP = 1,
GE.OP = 1,
GT.OP = 1,
AND.OP = 1,
OR.OP = 1,
NOT.OP = 1,
DOTSERR.OP = 0,
STARTASSIGN.OP = 1,
ENDASSIGN.OP = 1,
STARTSUBSET.OP = 2,
DFLTSUBSET.OP = 0,
STARTSUBASSIGN.OP = 2,
DFLTSUBASSIGN.OP = 0,
STARTC.OP = 2,
DFLTC.OP = 0,
STARTSUBSET2.OP = 2,
DFLTSUBSET2.OP = 0,
STARTSUBASSIGN2.OP = 2,
DFLTSUBASSIGN2.OP = 0,
DOLLAR.OP = 2,
DOLLARGETS.OP = 2,
ISNULL.OP = 0,
ISLOGICAL.OP = 0,
ISINTEGER.OP = 0,
ISDOUBLE.OP = 0,
ISCOMPLEX.OP = 0,
ISCHARACTER.OP = 0,
ISSYMBOL.OP = 0,
ISOBJECT.OP = 0,
ISNUMERIC.OP = 0,
VECSUBSET.OP = 1,
MATSUBSET.OP = 1,
VECSUBASSIGN.OP = 1,
MATSUBASSIGN.OP = 1,
AND1ST.OP = 2,
AND2ND.OP = 1,
OR1ST.OP = 2,
OR2ND.OP = 1,
GETVAR_MISSOK.OP = 1,
DDVAL_MISSOK.OP = 1,
VISIBLE.OP = 0,
SETVAR2.OP = 1,
STARTASSIGN2.OP = 1,
ENDASSIGN2.OP = 1,
SETTER_CALL.OP = 2,
GETTER_CALL.OP = 1,
SWAP.OP = 0,
DUP2ND.OP = 0,
SWITCH.OP = 4,
RETURNJMP.OP = 0,
STARTSUBSET_N.OP = 2,
STARTSUBASSIGN_N.OP = 2,
VECSUBSET2.OP = 1,
MATSUBSET2.OP = 1,
VECSUBASSIGN2.OP = 1,
MATSUBASSIGN2.OP = 1,
STARTSUBSET2_N.OP = 2,
STARTSUBASSIGN2_N.OP = 2,
SUBSET_N.OP = 2,
SUBSET2_N.OP = 2,
SUBASSIGN_N.OP = 2,
SUBASSIGN2_N.OP = 2,
LOG.OP = 1,
LOGBASE.OP = 1,
MATH1.OP = 2,
DOTCALL.OP = 2,
COLON.OP = 1,
SEQALONG.OP = 1,
SEQLEN.OP = 1,
BASEGUARD.OP = 2,
INCLNK.OP = 0,
DECLNK.OP = 0,
DECLNK_N.OP = 1,
INCLNKSTK.OP = 0,
DECLNKSTK.OP = 0
)

Opcodes.names <- names(Opcodes.argc)


##
## Disassembler
##

bcDecode <- function(code) {
    n <- length(code)
    ncode <- vector("list", n)
    ncode[[1]] <- code[1] # version number
    i <- 2
    while (i <= n) {
        name<-Opcodes.names[code[i]+1]
        argc<-Opcodes.argc[[code[i]+1]]
        ncode[[i]] <- as.name(name)
        i<-i+1
        if (argc > 0)
            for (j in 1:argc) {
                ncode[[i]]<-code[i]
                i<-i+1
            }
    }
    ncode
}

disassemble <- function(code) {
    .CodeSym <- as.name(".Code")
    disasm.const<-function(x)
        if (typeof(x)=="list" && length(x) > 0 && identical(x[[1]], .CodeSym))
            disasm(x) else x
    disasm <-function(code) {
        code[[2]]<-bcDecode(code[[2]])
        code[[3]]<-lapply(code[[3]], disasm.const)
        code
    }
    if (typeof(code)=="closure") {
        code <- .Internal(bodyCode(code))
        if (typeof(code) != "bytecode")
            stop("function is not compiled")
    }
    dput(disasm(.Internal(disassemble(code))))
}

# The compiler file is one GNU save-image frame containing an ordered list,
# not a workspace with named bindings. Evaluate only when loadcmp is called.
cmpfile <- function(infile, outfile, ascii = FALSE, env = .GlobalEnv,
                    verbose = FALSE, options = NULL, version = NULL) {
    if (!is.environment(env) || !identical(env, topenv(env)))
        stop("'env' must be a top level environment")
    if (missing(outfile))
        outfile <- paste0(sub("\\.[a-zA-Z0-9]$", "", infile), ".Rc")
    if (infile == outfile)
        stop("input and output file names are the same")
    forms <- parse(infile)
    if (!length(forms)) {
        warning("empty input file; no output written")
        return(invisible(NULL))
    }
    refs <- attr(forms, "srcref")
    compiled <- vector("list", length(forms))
    for (i in seq_along(forms)) {
        e <- forms[[i]]
        if (verbose) {
            if (is.call(e) && identical(e[[1L]], quote(`<-`)) &&
                is.call(e[[3L]]) && identical(e[[3L]][[1L]], quote(`function`)))
                cat(paste0("compiling function \"", e[[2L]], "\"\n"))
            else cat(paste("compiling expression", deparse(e, 20)[1L], "...\n"))
        }
        if (!is.call(e) || !identical(e[[1L]], quote(browser)))
            compiled[i] <- list(compile(e, env, options, refs[[i]]))
    }
    cat(sprintf("saving to file \"%s\" ... ", outfile))
    .Internal(save.to.file(compiled, outfile, ascii, version))
    cat("done\n")
    invisible(NULL)
}

loadcmp <- function(file, envir = .GlobalEnv, chdir = FALSE) {
    if (!(is.character(file) && file.exists(file)))
        stop(sprintf("file '%s' does not exist", file))
    exprs <- .Internal(load.from.file(file))
    if (!length(exprs)) return(invisible())
    if (chdir && (path <- dirname(file)) != ".") {
        old <- getwd()
        on.exit(setwd(old), add = TRUE)
        setwd(path)
    }
    for (i in exprs) eval(i, envir)
    invisible()
}
