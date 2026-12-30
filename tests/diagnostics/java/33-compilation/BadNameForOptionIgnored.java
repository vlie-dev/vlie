//! tests: J33018 add-exports-and-add-reads-bad-names
//! source: 27
//! options: --add-exports Bad!Name/p=java.base --add-reads java.base=m!
//! compilation: J33018 J33018
//! verdict: javac 27.0.1.1 accept h=bf7ecec7d4a13257 compiler.warn.bad.name.for.option@0:0 compiler.warn.bad.name.for.option@0:0
class BadNamesIgnored {
}
