//! tests: J06007 own-member-type-in-supertype-clause
//! verdict: javac 27.0.1.1 reject h=1c8b5c6e94073bd1 compiler.err.cant.resolve(-,kindname.class)@3:24
class Outer implements Inner {
                    // ^^^^^ J06007 own-member-type-in-supertype-clause
    interface Inner {}
}
