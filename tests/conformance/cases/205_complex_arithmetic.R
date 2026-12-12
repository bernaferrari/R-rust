print(as.complex(c(1, 2)) + as.complex(c(3, 4)))
print(as.complex(c(1, 2)) * as.complex(c(3, 4)))

# A squared denominator would overflow or underflow for every element.
z <- complex(real = c(1e200, 1e-200, 1e300, 1e-300),
             imaginary = c(1e200, 1e-200, -1e300, -1e-300))
stopifnot(all(Mod(z/z - 1) < .Machine$double.eps))
print(Mod(z))
print(log(z))
print(z^-1)
print(1/z)
print(c(1+1i, 1i, 1+0i)/0i)
print(0i^(1+1i))
print(1/complex(real = Inf, imaginary = Inf))
print(1i * complex(real = Inf, imaginary = 2))

for (z in list(complex(), 1i, complex(real = 1, imaginary = NaN),
               complex(real = NA_real_, imaginary = 2), NA_complex_)) {
    print(z == 1i)
    print(z != 0)
    print(tryCatch(z < 0, error = conditionMessage))
    print(tryCatch(z %/% 1i, error = conditionMessage))
    print(tryCatch(z %% 1i, error = conditionMessage))
    print(Re(z+2))
    print(Im(z+2))
    print(z^0)
}
print(matrix(c(1i, 1+1i), ncol = 1) == 1i)
dput(c(a = 1i, b = 0i) == 1i)
print(1i == c("0+1i", "1i", "abc", NA_character_))
print(1i < "abc")
