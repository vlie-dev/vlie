//! verdict: javac 27.0.1.1 reject h=91157efe7e476808 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:5
// ===== file: Dependency.java =====
class Other {}
// ===== file: User.java =====
class User {
    Missing field;
//  ^^^^^^^ J06007 missing-field-type
}
// ===== after edit: Dependency.java =====
class Missing {}
