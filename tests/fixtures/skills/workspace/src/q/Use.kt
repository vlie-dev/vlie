// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package q

import p.Shape

fun use(shape: Shape) = shape.area()
fun twice(shape: Shape) = use(shape) * 2
fun broken() = missing()
