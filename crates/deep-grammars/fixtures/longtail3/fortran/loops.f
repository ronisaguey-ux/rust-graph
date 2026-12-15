      PROGRAM LOOPS
      INTEGER I, N
      N = 3
      DO 10 I = 1, N
         N = N + I
   10 CONTINUE
      DO I = 1, N
         N = N - I
      END DO
      END
