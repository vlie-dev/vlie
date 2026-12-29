//! verdict: javac 25.0.5 reject h=172ab88091bbe158 compiler.err.try.without.catch.finally.or.resource.decls@2:26
class Foo { void foo() { try { } } }
                      // ^^^^^^^ J01068 no-catch-finally-or-resources
