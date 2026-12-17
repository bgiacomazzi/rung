# TwinCAT 3 files from other projects

Copied unchanged on 30 Nov 2026. Each folder holds the licence text of the
project its files come from.

| Folder | Project | Commit | Licence |
|---|---|---|---|
| `tcunit/` | https://github.com/tcunit/TcUnit | `425c62939bb81810879a244270d47d1b610a3bd3` | MIT |
| `toast/` | https://github.com/tomookay/TOAST | `90ac852e2688e219514e483a6d3cc27e955b61de` | MIT |
| `multi-plc-agent/` | https://github.com/Wayan123/multi-plc-agent | `c3b57dad2e9ad2c928277872378c6708acc4a5a3` | Apache-2.0 |

Paths inside each project:

- `tcunit/TcUnit/...` keeps the project's own layout below `TcUnit/`, so the
  folder opens as a project. Only 4 of the 67 source files that
  `TcUnit.plcproj` lists are here; the reader reports the other 63 as
  missing, and a test counts on that. `tcunit/PlcTask.TcTTO` is from
  `TcUnit-Verifier/TcUnit-Verifier_TwinCAT/TcUnit-Verifier_TwinCAT/TcUnitVerifier/`.
- `toast/FC_NOT.TcPOU` is `TwinCAT Project1/PLC1/PLC/FBs/FCs/FC_NOT.TcPOU`;
  `FB_ApplyLocks.TcPOU` is `TwinCAT Project1/PLC1/PLC/FBs/FBs/FB_ApplyLocks.TcPOU`;
  `POU_1.TcPOU` is `TwinCAT Project1/PLC1/PLC/POU_1.TcPOU`;
  `FB_Check.TcPOU` is `TwinCAT Project1/PLC1/FB_Check.TcPOU`.
- `multi-plc-agent/MAIN.TcPOU` is
  `contoh/beckhoff/02-digital-start-stop/native/Engineering/AgentPLC/MAIN.TcPOU`.
  It may have been written by a program rather than saved by TwinCAT.
