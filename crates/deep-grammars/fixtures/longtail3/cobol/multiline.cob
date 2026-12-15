       IDENTIFICATION DIVISION.
       PROGRAM-ID. MULTILINE.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 WS-A PIC 9(3)
          VALUE 1.
       01 WS-B PIC 9(3).
       PROCEDURE DIVISION.
       MAIN-PARA.
           MOVE WS-A
             TO WS-B.
           DISPLAY WS-B.
           STOP RUN.
