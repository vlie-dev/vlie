//! varies: interface and enum with same name
//! verdict: javac 25.0.5 reject h=3250e2c843c5194d compiler.err.duplicate.class@4:1
interface Shape {}
enum Shape { CIRCLE }
//~^ J05002 two-top-level-types
