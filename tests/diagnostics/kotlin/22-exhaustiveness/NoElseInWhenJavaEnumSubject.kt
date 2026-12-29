//! verdict: kotlinc 2.4.20 reject h=300592655a83e608 NO_ELSE_IN_WHEN@11:29
//! from: compiler/testData/diagnostics/tests/unqualifiedEnum/incorrectJava.kt
// ===== file: JavaEnum.java =====
public enum JavaEnum {
    FIRST,
    SECOND;

    public static JavaEnum alias = SECOND;
}
// ===== file: test.kt =====
fun pick(value: JavaEnum) = when (value) { //~ K22006 static-field-is-not-an-entry
    JavaEnum.FIRST -> 1
    JavaEnum.alias -> 2
}
