//! tests: J33018 add-exports-and-add-reads-bad-names
//! source: 25
//! options: --add-exports Bad!Name/p=java.base --add-reads java.base=m!
//! compilation: J33018 J33018
//! verdict: javac 25.0.5 accept h=85c603efa752e6b2 compiler.warn.bad.name.for.option@0:0 compiler.warn.bad.name.for.option@0:0
class BadNamesIgnored {
}
