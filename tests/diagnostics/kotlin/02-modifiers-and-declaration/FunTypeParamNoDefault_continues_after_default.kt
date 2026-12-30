//! verdict: kotlinc 2.4.20 reject h=a692d434d9140ca8 UNSUPPORTED@2:32
typealias Callback = (x: Int = 1, y: String) -> Int
                          // ^ K02002 continues-after-default
val ok: Int = 1
