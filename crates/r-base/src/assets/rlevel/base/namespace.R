
topenv <- function(envir = parent.frame(), matchThisEnv = getOption("topLevelEnvironment"))
    .Internal(topenv(envir, matchThisEnv))

getNamespaceExports <- function(ns)
    names(.Internal(rportNamespaceExportsEnv(asNamespace(ns))))

isNamespace <- function(ns) .Internal(isNamespaceEnv(ns))
isBaseNamespace <- function(ns) identical(ns, .BaseNamespaceEnv)

getNamespaceImports <- function(ns) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) NULL
    else ns[[".__NAMESPACE__."]][["imports"]]
}
