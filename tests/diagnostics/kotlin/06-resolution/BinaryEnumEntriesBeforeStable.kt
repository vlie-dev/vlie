//! language-version: 1.8
enum class Source { A }
val library = LazyThreadSafetyMode.entries //~ K06004
val source = Source.entries //~ K06004
