// Gamma, digamma, and log-beta ancillary routines for ACM TOMS 708.

use super::elementary::{DBL_EPSILON, alnrel, horner};
use crate::sysmath::{cos, fabs, sin};

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::log;
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::log;

const INT_MAX_I32: i32 = 2147483647;

pub(super) fn gam1(a: f64) -> f64 {
    // COMPUTATION OF 1/GAMMA(A+1) - 1  FOR -0.5 <= A <= 1.5

    let d = a - 0.5;
    // t := if(a > 1/2)  a-1  else  a  ==>  in [-0.5, 0.5]  <==>  |t| <= 0.5
    let t = if d > 0.0 { d - 0.5 } else { a };

    let w: f64;
    let bot: f64;
    let top: f64;
    if t < 0.0 {
        // L30:
        let r = [
            -0.422784335098468_f64,
            -0.771330383816272_f64,
            -0.244757765222226_f64,
            0.118378989872749_f64,
            9.30357293360349e-4_f64,
            -0.0118290993445146_f64,
            0.00223047661158249_f64,
            2.66505979058923e-4_f64,
            -1.32674909766242e-4_f64,
        ];
        let s1 = 0.273076135303957_f64;
        let s2 = 0.0559398236957378_f64;

        top = horner(t, &r);
        bot = horner(t, &[1.0, s1, s2]);
        w = top / bot;
        if d > 0.0 {
            t * w / a
        } else {
            a * (w + 0.5 + 0.5)
        }
    } else if t == 0.0 {
        // L10: a in {0, 1}
        0.0
    } else {
        // t > 0; L20:
        let p = [
            0.577215664901533_f64,
            -0.409078193005776_f64,
            -0.230975380857675_f64,
            0.0597275330452234_f64,
            0.0076696818164949_f64,
            -0.00514889771323592_f64,
            5.89597428611429e-4_f64,
        ];
        let q = [
            1.0_f64,
            0.427569613095214_f64,
            0.158451672430138_f64,
            0.0261132021441447_f64,
            0.00423244297896961_f64,
        ];

        top = horner(t, &p);
        bot = horner(t, &q);
        w = top / bot;
        if d > 0.0 {
            // L21:
            t / a * (w - 0.5 - 0.5)
        } else {
            a * w
        }
    }
}

pub(super) fn gamln1(a: f64) -> f64 {
    // EVALUATION OF LN(GAMMA(1 + A)) FOR -0.2 <= A <= 1.25

    let w: f64;
    if a < 0.6 {
        let p0 = 0.577215664901533_f64;
        let p1 = 0.844203922187225_f64;
        let p2 = -0.168860593646662_f64;
        let p3 = -0.780427615533591_f64;
        let p4 = -0.402055799310489_f64;
        let p5 = -0.0673562214325671_f64;
        let p6 = -0.00271935708322958_f64;
        let q1 = 2.88743195473681_f64;
        let q2 = 3.12755088914843_f64;
        let q3 = 1.56875193295039_f64;
        let q4 = 0.361951990101499_f64;
        let q5 = 0.0325038868253937_f64;
        let q6 = 6.67465618796164e-4_f64;
        w = ((((((p6 * a + p5) * a + p4) * a + p3) * a + p2) * a + p1) * a + p0)
            / ((((((q6 * a + q5) * a + q4) * a + q3) * a + q2) * a + q1) * a + 1.0);
        -(a) * w
    } else {
        // 0.6 <= a <= 1.25
        let r0 = 0.422784335098467_f64;
        let r1 = 0.848044614534529_f64;
        let r2 = 0.565221050691933_f64;
        let r3 = 0.156513060486551_f64;
        let r4 = 0.017050248402265_f64;
        let r5 = 4.97958207639485e-4_f64;
        let s1 = 1.24313399877507_f64;
        let s2 = 0.548042109832463_f64;
        let s3 = 0.10155218743983_f64;
        let s4 = 0.00713309612391_f64;
        let s5 = 1.16165475989616e-4_f64;
        let x = a - 0.5 - 0.5;
        w = (((((r5 * x + r4) * x + r3) * x + r2) * x + r1) * x + r0)
            / (((((s5 * x + s4) * x + s3) * x + s2) * x + s1) * x + 1.0);
        x * w
    }
}

pub(super) fn psi(x: f64) -> f64 {
    // Evaluation of the Digamma function psi(x)

    let piov4 = 0.785398163397448_f64; // == pi / 4
    let dx0 = 1.461632144968362341262659542325721325_f64;
    // zero of psi() to extended precision

    // COEFFICIENTS FOR RATIONAL APPROXIMATION OF
    // PSI(X) / (X - X0),  0.5 <= X <= 3.
    let p1 = [
        0.0089538502298197_f64,
        4.77762828042627_f64,
        142.441585084029_f64,
        1186.45200713425_f64,
        3633.51846806499_f64,
        4138.10161269013_f64,
        1305.60269827897_f64,
    ];
    let q1 = [
        44.8452573429826_f64,
        520.752771467162_f64,
        2210.0079924783_f64,
        3641.27349079381_f64,
        1908.310765963_f64,
        6.91091682714533e-6_f64,
    ];

    // COEFFICIENTS FOR RATIONAL APPROXIMATION OF
    // PSI(X) - LN(X) + 1 / (2*X),  X > 3.
    let p2 = [
        -2.12940445131011_f64,
        -7.01677227766759_f64,
        -4.48616543918019_f64,
        -0.648157123766197_f64,
    ];
    let q2 = [
        32.2703493791143_f64,
        89.2920700481861_f64,
        54.6117738103215_f64,
        7.77788548522962_f64,
    ];

    let w: f64;
    let z: f64;
    let _den: f64;
    let _upper: f64;
    let mut aug: f64;
    let _sgn: f64;
    let xmx0: f64;
    let mut xmax1: f64;
    let mut x = x;

    // XMAX1 = THE SMALLEST POSITIVE FLOATING POINT CONSTANT
    // WITH ENTIRELY INT REPRESENTATION.
    xmax1 = INT_MAX_I32 as f64;
    let d2 = 0.5 / DBL_EPSILON; // = 0.5 / (0.5 * DBL_EPS) = 1/DBL_EPSILON = 2^52
    if xmax1 > d2 {
        xmax1 = d2;
    }

    // XSMALL = ABSOLUTE ARGUMENT BELOW WHICH PI*COTAN(PI*X)
    // MAY BE REPRESENTED BY 1/X.
    let xsmall: f64 = 1e-9;

    aug = 0.0;
    if x < 0.5 {
        // X < 0.5, USE REFLECTION FORMULA
        // PSI(1-X) = PSI(X) + PI * COTAN(PI*X)
        if fabs(x) <= xsmall {
            if x == 0.0 {
                return 0.0; // L_err
            }
            // 0 < |X| <= XSMALL. USE 1/X AS A SUBSTITUTE FOR PI*COTAN(PI*X)
            aug = -1.0 / x;
        } else {
            // |x| > xsmall
            // L100: REDUCTION OF ARGUMENT FOR COTAN
            let mut w_val = -x;
            let mut sgn = piov4;
            if w_val <= 0.0 {
                w_val = -w_val;
                sgn = -sgn;
            }
            // MAKE AN ERROR EXIT IF |X| >= XMAX1
            if w_val >= xmax1 {
                return 0.0; // L_err
            }
            let nq = w_val as i32;
            w_val -= nq as f64;
            let nq2 = (w_val * 4.0) as i32;
            w_val = (w_val - nq2 as f64 * 0.25) * 4.0;

            // W IS NOW RELATED TO THE FRACTIONAL PART OF 4. * X.
            // ADJUST ARGUMENT TO CORRESPOND TO VALUES IN FIRST QUADRANT AND DETERMINE SIGN
            let n = nq2 / 2;
            let w_adj = if n + n != nq2 { 1.0 - w_val } else { w_val };
            z = piov4 * w_adj;
            let m = n / 2;
            let mut sgn2 = sgn;
            if m + m != n {
                sgn2 = -sgn;
            }

            // DETERMINE FINAL VALUE FOR -PI*COTAN(PI*X)
            let n = (nq2 + 1) / 2;
            let m = n / 2;
            let m2 = m + m;
            if m2 == n {
                // CHECK FOR SINGULARITY
                if z == 0.0 {
                    return 0.0; // L_err
                }
                // USE COS/SIN AS A SUBSTITUTE FOR COTAN
                aug = sgn2 * (cos(z) / sin(z) * 4.0);
            } else {
                // L140:
                aug = sgn2 * (sin(z) / cos(z) * 4.0);
            }
        }
        x = 1.0 - x;
    }
    // L200:
    if x <= 3.0 {
        // 0.5 <= X <= 3.
        let mut den = x;
        let mut upper = p1[0] * x;

        for i in 1..=5 {
            den = (den + q1[i - 1]) * x;
            upper = (upper + p1[i]) * x;
        }

        den = (upper + p1[6]) / (den + q1[5]);
        xmx0 = x - dx0;
        return den * xmx0 + aug;
    }

    // IF X >= XMAX1, PSI = LN(X)
    if x < xmax1 {
        // 3. < X < XMAX1
        w = 1.0 / (x * x);
        let mut den = w;
        let mut upper = p2[0] * w;

        for i in 1..=3 {
            den = (den + q2[i - 1]) * w;
            upper = (upper + p2[i]) * w;
        }

        aug = upper / (den + q2[3]) - 0.5 / x + aug;
    }
    aug + log(x)
}

pub(super) fn betaln(a0: f64, b0: f64) -> f64 {
    // Evaluation of the logarithm of the beta function ln(beta(a0,b0))

    let mut a = a0.min(b0);
    let mut b = a0.max(b0);

    if a < 8.0 {
        if a < 1.0 {
            // A < 1
            if b < 8.0 {
                return gamln(a) + (gamln(b) - gamln(a + b));
            } else {
                return gamln(a) + algdiv(a, b);
            }
        }
        // else: 1 <= A < 8
        if a < 2.0 {
            if b <= 2.0 {
                return gamln(a) + gamln(b) - gsumln(a, b);
            }
            if b < 8.0 {
                let w = 0.0;
                // L40: 1 < A <= B < 8 : reduction of B
                let n = b as i32 - 1;
                let mut z = 1.0;
                for _i in 1..=n {
                    b += -1.0;
                    z *= b / (a + b);
                }
                return w + log(z) + (gamln(a) + (gamln(b) - gsumln(a, b)));
            }
            return gamln(a) + algdiv(a, b);
        }
        // else L30: REDUCTION OF A WHEN B <= 1000
        if b <= 1e3 {
            let n = a as i32 - 1;
            let mut w = 1.0;
            for _i in 1..=n {
                a += -1.0;
                let h = a / b;
                w *= h / (h + 1.0);
            }
            let w = log(w);

            if b >= 8.0 {
                return w + gamln(a) + algdiv(a, b);
            }

            // L40: 1 < A <= B < 8 : reduction of B
            let n = b as i32 - 1;
            let mut z = 1.0;
            for _i in 1..=n {
                b += -1.0;
                z *= b / (a + b);
            }
            w + log(z) + (gamln(a) + (gamln(b) - gsumln(a, b)))
        } else {
            // L50: reduction of A when B > 1000
            let n = a as i32 - 1;
            let mut w = 1.0;
            for _i in 1..=n {
                a += -1.0;
                w *= a / (a / b + 1.0);
            }
            log(w) - (n as f64) * log(b) + (gamln(a) + algdiv(a, b))
        }
    } else {
        // L60: A >= 8
        let e = 0.918938533204673_f64; // e == 0.5*LN(2*PI)
        let w = bcorr(a, b);
        let h = a / b;
        let u = -(a - 0.5) * log(h / (h + 1.0));
        let v = b * alnrel(h);
        if u > v {
            log(b) * -0.5 + e + w - v - u
        } else {
            log(b) * -0.5 + e + w - u - v
        }
    }
}

fn gsumln(a: f64, b: f64) -> f64 {
    // EVALUATION OF THE FUNCTION LN(GAMMA(A + B))
    // FOR 1 <= A <= 2  AND  1 <= B <= 2

    let x = a + b - 2.0; // in [0, 2]

    if x <= 0.25 {
        return gamln1(x + 1.0);
    }

    if x <= 1.25 {
        return gamln1(x) + alnrel(x);
    }
    // else x > 1.25 :
    gamln1(x - 1.0) + log(x * (x + 1.0))
}

pub(super) fn bcorr(a0: f64, b0: f64) -> f64 {
    // EVALUATION OF  DEL(A0) + DEL(B0) - DEL(A0 + B0)  WHERE
    // LN(GAMMA(A)) = (A - 0.5)*LN(A) - A + 0.5*LN(2*PI) + DEL(A).
    // IT IS ASSUMED THAT A0 >= 8 AND B0 >= 8.

    let c0 = 0.0833333333333333_f64;
    let c1 = -0.00277777777760991_f64;
    let c2 = 7.9365066682539e-4_f64;
    let c3 = -5.9520293135187e-4_f64;
    let c4 = 8.37308034031215e-4_f64;
    let c5 = -0.00165322962780713_f64;

    let a = a0.min(b0);
    let b = a0.max(b0);

    let h = a / b;
    let c = h / (h + 1.0);
    let x = 1.0 / (h + 1.0);
    let x2 = x * x;

    // SET s<n> := (1 - x^n)/(1 - x)
    let s3 = x + x2 + 1.0;
    let s5 = x + x2 * s3 + 1.0;
    let s7 = x + x2 * s5 + 1.0;
    let s9 = x + x2 * s7 + 1.0;
    let s11 = x + x2 * s9 + 1.0;

    // SET W = DEL(B) - DEL(A + B)
    let mut t = 1.0 / b;
    t *= t; // t := 1 / b^2
    let w = ((((c5 * s11 * t + c4 * s9) * t + c3 * s7) * t + c2 * s5) * t + c1 * s3) * t + c0;
    let w = w * c / b;

    // COMPUTE  DEL(A) + W
    t = 1.0 / a;
    t *= t; // t := 1 / a^2
    (((((c5 * t + c4) * t + c3) * t + c2) * t + c1) * t + c0) / a + w
}

pub(super) fn algdiv(a: f64, b: f64) -> f64 {
    // COMPUTATION OF LN(GAMMA(B)/GAMMA(A+B)) WHEN B >= 8
    // IN THIS ALGORITHM, DEL(X) IS THE FUNCTION DEFINED BY
    // LN(GAMMA(X)) = (X - 0.5)*LN(X) - X + 0.5*LN(2*PI) + DEL(X).

    let c0 = 0.0833333333333333_f64;
    let c1 = -0.00277777777760991_f64;
    let c2 = 7.9365066682539e-4_f64;
    let c3 = -5.9520293135187e-4_f64;
    let c4 = 8.37308034031215e-4_f64;
    let c5 = -0.00165322962780713_f64;

    let _c: f64;
    let _d: f64;
    let _h: f64;
    let _t: f64;
    let _u: f64;
    let _v: f64;
    let _w: f64;
    let _x: f64;
    let _s3: f64;
    let _s5: f64;
    let _x2: f64;
    let _s7: f64;
    let _s9: f64;
    let _s11: f64;

    let (_h, c, x, d) = if a > b {
        let h_val = b / a;
        let c_val = 1.0 / (h_val + 1.0);
        let x_val = h_val / (h_val + 1.0);
        let d_val = a + (b - 0.5);
        (h_val, c_val, x_val, d_val)
    } else {
        let h_val = a / b;
        let c_val = h_val / (h_val + 1.0);
        let x_val = 1.0 / (h_val + 1.0);
        let d_val = b + (a - 0.5);
        (h_val, c_val, x_val, d_val)
    };

    // Set s<n> = (1 - x^n)/(1 - x) :
    let x2 = x * x;
    let s3 = x + x2 + 1.0;
    let s5 = x + x2 * s3 + 1.0;
    let s7 = x + x2 * s5 + 1.0;
    let s9 = x + x2 * s7 + 1.0;
    let s11 = x + x2 * s9 + 1.0;

    // w := Del(b) - Del(a + b)
    let t = 1.0 / (b * b);
    let w = ((((c5 * s11 * t + c4 * s9) * t + c3 * s7) * t + c2 * s5) * t + c1 * s3) * t + c0;
    let w = w * c / b;

    // COMBINE THE RESULTS
    let u = d * alnrel(a / b);
    let v = a * (log(b) - 1.0);
    if u > v { w - v - u } else { w - u - v }
}

fn gamln(a: f64) -> f64 {
    // Evaluation of  ln(gamma(a))  for positive a

    let d = 0.418938533204673_f64; // d == 0.5*(LN(2*PI) - 1)

    let c0 = 0.0833333333333333_f64;
    let c1 = -0.00277777777760991_f64;
    let c2 = 7.9365066682539e-4_f64;
    let c3 = -5.9520293135187e-4_f64;
    let c4 = 8.37308034031215e-4_f64;
    let c5 = -0.00165322962780713_f64;

    if a <= 0.8 {
        gamln1(a) - log(a)
    } else if a <= 2.25 {
        gamln1(a - 0.5 - 0.5)
    } else if a < 10.0 {
        let n = a as i32 - 1;
        let mut t = a;
        let mut w = 1.0;
        for _i in 1..=n {
            t += -1.0;
            w *= t;
        }
        gamln1(t - 1.0) + log(w)
    } else {
        // a >= 10
        let t = 1.0 / (a * a);
        let w = (((((c5 * t + c4) * t + c3) * t + c2) * t + c1) * t + c0) / a;
        d + w + (a - 0.5) * (log(a) - 1.0)
    }
}
