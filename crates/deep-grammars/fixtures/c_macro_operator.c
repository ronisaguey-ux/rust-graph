/* a macro can spell an operator between two operands */
#define LS <<
#define RS >>

int fold(int w, int x)
{
    return (w LS 24) | (x RS 8);
}
