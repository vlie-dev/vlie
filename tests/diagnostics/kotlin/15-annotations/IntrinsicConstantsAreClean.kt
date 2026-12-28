//! expect: none
//! options: -XXLanguage:+IntrinsicConstEvaluation
//! verdict: kotlinc 2.4.20 accept h=edb2934912192781
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

enum class TargetKind { SERVICE, WORKER }

annotation class Route(val path: String, val tag: String, val symbol: Char)

@Route(
    path = "/api/${TargetKind.SERVICE.name.lowercase()}",
    tag = "  primary  ".trim().uppercase(),
    symbol = Char(65),
)
class ServiceEndpoint

const val TRIMMED = """
    |alpha
    |beta
""".trimMargin()
