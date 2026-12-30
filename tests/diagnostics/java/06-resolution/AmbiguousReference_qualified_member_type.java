//! verdict: javac 27.0.1.1 reject h=4df4195ede33b9d6 compiler.err.ref.ambiguous@7:9
interface Left { class M {} }
interface Right { class M {} }
class Both implements Left, Right {}
class Hides extends Both { class M {} }
class Use {
    Both.M ambiguous; //~ J06003 qualified-inherited-member-types
    Hides.M unique;
}
