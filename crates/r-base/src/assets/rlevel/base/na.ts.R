na.contiguous <- function(object, ...) {
    # GNU's arrangement exactly — the longest run of complete values
    # exactly as the contiguous arrangement arranges.
    if (all(!is.na(object))) return(object)
    best_start <- 0
    best_len <- 0
    cur_start <- 0
    cur_len <- 0
    for (i in seq_along(object)) {
        if (is.na(object[i])) {
            if (cur_len > best_len) {
                best_len <- cur_len
                best_start <- cur_start
            }
            cur_len <- 0
        } else {
            if (cur_len == 0) cur_start <- i
            cur_len <- cur_len + 1
        }
    }
    if (cur_len > best_len) {
        best_len <- cur_len
        best_start <- cur_start
    }
    keep <- best_start:(best_start + best_len - 1)
    omitted <- setdiff(seq_along(object), keep)
    # GNU's arrangement exactly — the dropped positions ride the na.action
    # attribute exactly as the contiguous arrangement arranges.
    structure(object[keep], na.action = omitted, class = "na.contiguous")
}
