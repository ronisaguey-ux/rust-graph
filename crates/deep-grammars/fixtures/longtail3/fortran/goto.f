      PROGRAM GOTOS
      INTEGER I
      I = 1
      GO TO 10
      GO TO ( 10, 20, 30 ), I
      GOTO 20
   10 CONTINUE
   20 CONTINUE
   30 CONTINUE
      END
