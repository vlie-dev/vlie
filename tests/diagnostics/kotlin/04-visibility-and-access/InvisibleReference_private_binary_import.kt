//! verdict: kotlinc 2.4.20 reject h=b8d7040339052638 INVISIBLE_REFERENCE@3:25
//! tests: K04002 private-binary-import
import java.lang.System.props //~ K04002
