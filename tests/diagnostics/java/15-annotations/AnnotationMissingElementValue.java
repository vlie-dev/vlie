//! verdict: javac 25.0.5 reject h=2201dc9704e841d6 compiler.err.annotation.missing.default.value@3:1
@interface Tag { String name(); }
@Tag class C {}
//~^ J15003 no-value-supplied
