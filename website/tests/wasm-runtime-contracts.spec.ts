import { test, expect } from "@playwright/test"

test("match.call preserves S3 source expressions and matches formal arguments", async ({
  page,
}) => {
  await page.goto("/console/")
  const output = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      const result = []
      for (const code of [
        "identical(body(alist),quote(as.list(sys.call())[-1L]))",
        "local({f<-function(...)match.call(call=quote(f(...,...)));g<-function(...)f(...);identical(g(1,2),quote(f(1,2)))})",
        "local({a<-alist(stop('unforced'),z=3);identical(a,list(quote(stop('unforced')),z=3))})",
        "x<-1:3;y<-structure(x,class='a');!is.object(x)&&is.object(y)",
        "local({f<-function(alpha,beta=2)match.call();identical(f(be=4,1),quote(f(alpha=1,beta=4)))})",
        "identical(match.call(definition=function(alpha,beta=2){},call=quote(f(be=4,1))),quote(f(alpha=1,beta=4)))",
        "local({h<-function(x,...)UseMethod('h');h.a<-function(x,...)match.call();identical(h(structure(1,class='a'),k=3),quote(h.a(x=structure(1,class='a'),k=3)))})",
      ])
        result.push((await runtime.run(code, "console")).output.trim())
      return result
    } finally {
      runtime.dispose()
    }
  })
  expect(output).toEqual(Array(7).fill("[1] TRUE"))
})

test("interactive plots retain layers across commands in the actual Wasm worker", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const split = new RRuntime()
    const combined = new RRuntime()
    try {
      await split.run("plot(1:2)", "interactive")
      const text = await split.run("2 + 2", "interactive")
      const actual = await split.run("lines(2:1, col='red')", "interactive")
      const expected = await combined.run(
        "plot(1:2); lines(2:1, col='red')",
        "interactive"
      )
      return {
        text: text.output,
        textHasPlot: !!text.png,
        actual: Array.from(actual.png ?? []),
        expected: Array.from(expected.png ?? []),
      }
    } finally {
      split.dispose()
      combined.dispose()
    }
  })
  expect(result.text).toContain("4")
  expect(result.textHasPlot).toBe(false)
  expect(result.actual.length).toBeGreaterThan(100)
  expect(result.actual).toEqual(result.expected)
})

test("named S4 signatures dispatch and reject invalid argument names recoverably", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      await runtime.run(
        "setGeneric('mix',function(x,y) standardGeneric('mix'))",
        "console"
      )
      let error = ""
      try {
        await runtime.run(
          "setMethod('mix',c(z='numeric'),function(x,y) 'wrong')",
          "console"
        )
      } catch (cause) {
        error = String(cause)
      }
      const value = await runtime.run(
        "setMethod('mix',c(y='character',x='numeric'),function(x,y) 'matched'); mix(1,'a')",
        "console"
      )
      return { error, output: value.output }
    } finally {
      runtime.dispose()
    }
  })
  expect(result.error).toContain(
    "there are named arguments (‘z’) in the method signature that are missing from the generic signature, for function ‘mix’"
  )
  expect(result.output).toContain("matched")
})

test("S4 generic method tables are independent", async ({ page }) => {
  await page.goto("/console/")
  const output = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      return (
        await runtime.run(
          "setGeneric('aa',function(x) standardGeneric('aa')); setMethod('aa','numeric',function(x) 'a'); setGeneric('bb',function(x) standardGeneric('bb')); setMethod('bb','numeric',function(x) 'b'); cat(aa(1),bb(1))",
          "console"
        )
      ).output
    } finally {
      runtime.dispose()
    }
  })
  expect(output).toBe('[1] "aa"\n[1] "bb"\na b')
})

test("nested grob edits preserve the original in Wasm", async ({ page }) => {
  await page.goto("/console/")
  const output = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      return (
        await runtime.run(
          "library(grid); g <- grobTree(grobTree(rectGrob(name='leaf',gp=gpar(fill='red',col='black')),name='inner')); before <- serialize(g,NULL); h <- editGrob(g,'leaf',gp=gpar(col='blue')); identical(before,serialize(g,NULL)) && identical(getGrob(h,gPath('inner','leaf'))$gp$fill,'red') && identical(getGrob(h,'leaf')$gp$col,'blue')",
          "console"
        )
      ).output
    } finally {
      runtime.dispose()
    }
  })
  expect(output).toContain("TRUE")
})

test("long vector density and deparsing remain within string buffer allocation", async ({
  page,
}) => {
  await page.goto("/console/")
  const output = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      return (
        await runtime.run(
          'x <- seq(-4, 4, length.out=300); y <- dnorm(x); cat(length(y), "\\n"); cat(nchar(paste(deparse(x), collapse="")) > 1000)',
          "console"
        )
      ).output
    } finally {
      runtime.dispose()
    }
  })
  expect(output).toContain("300")
  expect(output).toContain("TRUE")
})

test("simulation drawing is silent while explicit NULL and custom method results remain visible", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const { examples } = await import("/src/data/examples.ts")
    const runtime = new RRuntime()
    try {
      const example = examples.find((item) => item.id === "constellation")!
      const drawing = await runtime.run(example.code, "interactive")
      const explicit = await runtime.run("print(NULL)", "interactive")
      const custom = await runtime.run(
        "x <- structure(1,class='probe'); plot.probe <- function(x,...) 42; plot(x)",
        "interactive"
      )
      return {
        drawing: drawing.output,
        image: !!drawing.png,
        explicit: explicit.output,
        custom: custom.output,
      }
    } finally {
      runtime.dispose()
    }
  })
  expect(result.drawing).toBe("")
  expect(result.image).toBe(true)
  expect(result.explicit.trim()).toBe("NULL")
  expect(result.custom).toContain("42")
})

test("interpreted active bindings and caller-scoped grid methods work in Wasm", async ({
  page,
}) => {
  await page.goto("/console/")
  const output = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      const result = await runtime.run(
        `old <- compiler::enableJIT(0)
         e <- new.env()
         makeActiveBinding('x', function() { gc(); list(b=2) }, e)
         f <- function() c(list(a=1),x)
         environment(f) <- e
         active <- identical(f(),list(a=1,b=2))
         library(grid)
         editDetails.custom <- function(x,specs) x$foo + specs$foo
         g <- structure(list(foo=1,name='g',gp=gpar(),vp=NULL),class=c('custom','grob','gDesc'))
         edited <- editGrob(g,foo=3)
         alias <- identity
         called <- do.call(alias,list(quote(x)),quote=TRUE,envir=e)
         cat(active,edited,identical(called,quote(x)))`,
        "console"
      )
      return result.output
    } finally {
      runtime.dispose()
    }
  })
  expect(output.trim()).toBe("TRUE 6 TRUE")
})

test("S3 group methods and serialized call tails work in the Wasm worker", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      return await runtime.run(
        `
        Math.foo <- function(x, ...) structure(NextMethod(), class = class(x))
        Ops.foo <- function(e1, e2) structure(NextMethod(), class = "foo")
        Summary.foo <- function(..., na.rm = FALSE) NextMethod()
        Complex.foo <- function(z) structure(NextMethod(), class = class(z))
        x <- structure(c(-1, 2), class = "foo")
        z <- structure(1 + 2i, class = "foo")
        expr <- quote(f(1L, b = 2L))
        stopifnot(identical(class(abs(x)), "foo"), identical(class(x + 1), "foo"),
                  sum(x) == 1, identical(class(Re(z)), "foo"),
                  identical(expr, unserialize(serialize(expr, NULL))))
        Ops.expr <- function(e1,e2) deparse(substitute(e1))
        w <- structure(1,class="expr")
        stopifnot(identical(w + 1,"w"))
        inherited <- structure(c(1, 2), class="unhandled") + 1
        stopifnot(identical(class(inherited), "unhandled"))
        f <- function() { on.exit(gc()); return(c(4L, 5L)) }
        stopifnot(identical(f(), c(4L, 5L)))
        cat("group and serialization contracts passed")
      `,
        "console"
      )
    } finally {
      runtime.dispose()
    }
  })
  expect(result.output.trim()).toBe("group and serialization contracts passed")
})

test("named virtual file constructors avoid host process assumptions", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      const deferred = await runtime.run(
        "con<-file('named.txt');before<-isOpen(con);close(con);!before",
        "console"
      )
      const opened = await runtime.run(
        "con<-file('named-open.txt',open='w');writeLines('hello',con);close(con);identical(readLines('named-open.txt',warn=FALSE),'hello')",
        "console"
      )
      const anonymous = await runtime.run(
        "local({con<-file('');on.exit(close(con));writeLines('anonymous',con);identical(readLines(con,warn=FALSE),'anonymous')})",
        "console"
      )
      const recovery = await runtime.run("1+1", "console")
      return {
        deferred: deferred.output,
        opened: opened.output,
        anonymous: anonymous.output,
        recovery: recovery.output,
      }
    } finally {
      runtime.dispose()
    }
  })
  expect(result.deferred).toBe("[1] TRUE\n")
  expect(result.opened).toBe("[1] TRUE\n")
  expect(result.anonymous).toBe("[1] TRUE\n")
  expect(result.recovery).toBe("[1] 2\n")
})

test("closing grid releases the interactive device and the worker can draw again", async ({
  page,
}) => {
  await page.goto("/console/")
  const result = await page.evaluate(async () => {
    const { RRuntime } = await import("/src/runtime/r-runtime.ts")
    const runtime = new RRuntime()
    try {
      const closed = await runtime.run(
        `library(grid)
         stopifnot(identical(dev.cur(), dev.list()))
         suppressWarnings(unloadNamespace("grid"))
         graphics.off()
         graphics.off()
         cat(isNamespaceLoaded("grid"), dev.cur(), is.null(dev.list()))`,
        "interactive"
      )
      const next = await runtime.run(
        `library(grid)
         grid.newpage()
         grid.rect(gp = gpar(fill = "red"))`,
        "interactive"
      )
      return { status: closed.output.trim(), drew: !!next.png }
    } finally {
      runtime.dispose()
    }
  })
  expect(result).toEqual({ status: "FALSE 1 TRUE", drew: true })
})
