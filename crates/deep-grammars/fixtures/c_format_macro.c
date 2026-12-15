/* a macro expands to the rest of a format string */
#define PRIu64 "lu"

int show(unsigned long value)
{
    return printf("%" PRIu64 "\n", value);
}
