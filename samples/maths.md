# Maths samples

Formulas in the three ways GitHub supports, for checking size, alignment and colour.

## Inline

Euler's identity $e^{i\pi} + 1 = 0$ links five constants. A fraction such as $\frac{a}{b}$ or
a root like $\sqrt{x^2 + y^2}$ should sit on the line of text, and so should letters with
tails like $y_j$ and $\beta$. Prices such as $5 and $10 are not maths.

## Display

The sum of the first $n$ whole numbers:

$$
\sum_{k=1}^{n} k = \frac{n(n+1)}{2}
$$

The Gaussian integral:

$$\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}$$

## Math code block

```math
\begin{pmatrix} a & b \\ c & d \end{pmatrix}^{-1}
= \frac{1}{ad - bc} \begin{pmatrix} d & -b \\ -c & a \end{pmatrix}
```

## Energy $E=mc^2$

A heading with maths in it. [Link to this heading](#energy-emc2).

## Aligned equations

$$
\begin{aligned}
(a + b)^2 &= a^2 + 2ab + b^2 \\
(a - b)^2 &= a^2 - 2ab + b^2
\end{aligned}
$$

## A broken formula

This one uses a command that doesn't exist, so it shows as source: $x + \notacommand{y}$
(hover it to see why).
