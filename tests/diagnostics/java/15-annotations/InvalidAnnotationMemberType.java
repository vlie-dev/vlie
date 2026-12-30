//! verdict: javac 27.0.1.1 reject h=27dec7a271bb033e compiler.err.invalid.annotation.member.type@5:5 compiler.err.invalid.annotation.member.type@7:9 compiler.err.invalid.annotation.member.type@9:8
import java.util.List;

@interface Settings {
    Object any();
//  ^^^^^^ J15014 object-element
    List<String> names();
//  ^^^^^^^^^^^^ J15014 interface-element
    int[][] grid();
//  ^^^^^^^ J15014 two-dimensional-array-element
}
