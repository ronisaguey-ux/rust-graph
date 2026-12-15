       IDENTIFICATION DIVISION.
       PROGRAM-ID. THRUPROC.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 WS-N PIC 9(2) VALUE 0.
       PROCEDURE DIVISION.
       MAIN-PARA.
           PERFORM ADD-ONE THRU ADD-TWO.
           DISPLAY WS-N.
           STOP RUN.
       ADD-ONE.
           ADD 1 TO WS-N.
       ADD-TWO.
           IF WS-N > 0 THEN
               DISPLAY 'POSITIVE'
           ELSE
               DISPLAY 'ZERO'
           END-IF.
