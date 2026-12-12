// Direct ABI of the pinned util.c implementation. Compare the raw result
// before any SEXP conversion can quiet a signaling NaN or erase its sign.
#include <R.h>
#include <Rinternals.h>
#include <string.h>

extern double R_strtod5(const char *, char **, char, Rboolean, int);

SEXP number_probe(SEXP input, SEXP allow_na, SEXP exact)
{
    const char *start = CHAR(STRING_ELT(input, 0));
    char *end = NULL;
    double value = R_strtod5(start, &end, '.', asLogical(allow_na), asInteger(exact));
    SEXP result = PROTECT(allocVector(VECSXP, 3));
    SEXP bytes = PROTECT(allocVector(RAWSXP, sizeof(value)));
    memcpy(RAW(bytes), &value, sizeof(value));
    SET_VECTOR_ELT(result, 0, bytes);
    SET_VECTOR_ELT(result, 1, ScalarInteger((int)(end - start)));
    SET_VECTOR_ELT(result, 2, ScalarLogical(ISNA(value)));
    UNPROTECT(2);
    return result;
}
