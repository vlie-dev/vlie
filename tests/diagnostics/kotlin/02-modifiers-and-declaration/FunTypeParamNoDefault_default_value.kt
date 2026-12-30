//! verdict: kotlinc 2.4.20 reject h=0b91da216dbb20c7 UNSUPPORTED@2:32
typealias Callback = (x: Int = 1) -> Unit
                          // ^ K02002 default-value
