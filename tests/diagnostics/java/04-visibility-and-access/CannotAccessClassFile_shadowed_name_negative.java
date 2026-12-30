//! tests: J04005 shadowed-simple-name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0f40045a710e3b8c
// JLS 6.4.1: a type parameter or a member type shadows the class an on-demand
// import gives.
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: TypeParameter.java =====
import com.example.*;

class TypeParameter<Bad> {
    Bad field;

    <Bad> void m(Bad b) {}
}
// ===== file: MemberType.java =====
import com.example.*;

class MemberType {
    static class Bad {}

    Bad field;
}
