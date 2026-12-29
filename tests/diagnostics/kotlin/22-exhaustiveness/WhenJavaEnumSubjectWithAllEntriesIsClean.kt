//! verdict: kotlinc 2.4.20 accept h=7589fb09d7687703
//! tests: K22006 every-java-entry
//! expect: none
// ===== file: JavaEnum.java =====
public enum JavaEnum {
    FIRST,
    SECOND;

    public static JavaEnum alias = SECOND;
}
// ===== file: test.kt =====
fun pick(value: JavaEnum) = when (value) {
    JavaEnum.FIRST -> 1
    JavaEnum.SECOND -> 2
}
