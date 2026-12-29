//! verdict: kotlinc 2.4.20 reject h=195a91fe01286603 UNSUPPORTED@2:16 UNSUPPORTED@4:16
typealias F = (val x: Int) -> Unit
            // ^^^ K02004 val-or-var-on-param
typealias G = (var y: Int) -> Unit
            // ^^^ K02004 val-or-var-on-param
