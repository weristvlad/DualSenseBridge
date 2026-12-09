# Standalone Windows Core Audio configurator for DualSense Bridge
# Sets Speakers (DualSense Wireless Controller / DualSense Edge):
#   - Speaker Setup: Quadraphonic (4ch, 48000 Hz, 16-bit PCM, KSAUDIO_SPEAKER_QUAD = 0x33)
#   - Full-range speakers: Enabled
#   - Audio Enhancements / Spatial APO layers: OFF (PKEY_AudioEndpoint_Disable_SysFx = 1)
#   - Device Master Volume & all per-app Volume Mixer sliders on DualSense: 100%, Unmuted
param([switch]$NoElevate)

$ErrorActionPreference = 'Stop'

if (-not $NoElevate) {
    $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        Start-Process -FilePath 'powershell.exe' `
            -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $PSCommandPath + '"')) `
            -Verb RunAs
        exit 0
    }
}

$code = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class DualSenseAudioCfg {
    [StructLayout(LayoutKind.Sequential)]
    struct PROPERTYKEY {
        public Guid fmtid;
        public uint pid;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct PROPVARIANT {
        public ushort vt;
        public ushort wReserved1;
        public ushort wReserved2;
        public ushort wReserved3;
        public IntPtr data1;
        public IntPtr data2;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    struct WAVEFORMATEXTENSIBLE {
        public ushort wFormatTag;
        public ushort nChannels;
        public uint nSamplesPerSec;
        public uint nAvgBytesPerSec;
        public ushort nBlockAlign;
        public ushort wBitsPerSample;
        public ushort cbSize;
        public ushort wValidBitsPerSample;
        public uint dwChannelMask;
        public Guid SubFormat;
    }

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator {
        [PreserveSig] int EnumAudioEndpoints(int dataFlow, uint dwStateMask, out IMMDeviceCollection ppDevices);
    }

    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection {
        [PreserveSig] int GetCount(out uint pcDevices);
        [PreserveSig] int Item(uint nDevice, out IMMDevice ppDevice);
    }

    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice {
        [PreserveSig] int Activate(ref Guid iid, uint dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
        [PreserveSig] int OpenPropertyStore(uint stgmAccess, out IPropertyStore ppProperties);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string ppstrId);
    }

    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore {
        [PreserveSig] int GetCount(out uint cProps);
        [PreserveSig] int GetAt(uint iProp, out PROPERTYKEY pkey);
        [PreserveSig] int GetValue(ref PROPERTYKEY key, out PROPVARIANT pv);
        [PreserveSig] int SetValue(ref PROPERTYKEY key, ref PROPVARIANT propvar);
        [PreserveSig] int Commit();
    }

    [ComImport, Guid("F8679F50-850A-41CF-9C72-430F290290C8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPolicyConfig {
        [PreserveSig] int GetMixFormat(string pszDeviceName, IntPtr ppFormat);
        [PreserveSig] int GetDeviceFormat(string pszDeviceName, bool bDefault, IntPtr ppFormat);
        [PreserveSig] int ResetDeviceFormat(string pszDeviceName);
        [PreserveSig] int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string pszDeviceName, ref WAVEFORMATEXTENSIBLE pEndpointFormat, ref WAVEFORMATEXTENSIBLE pMixFormat);
        [PreserveSig] int GetProcessingPeriod(string pszDeviceName, bool bDefault, IntPtr pmftDefaultPeriod, IntPtr pmftMinimumPeriod);
        [PreserveSig] int SetProcessingPeriod(string pszDeviceName, IntPtr pmftPeriod);
        [PreserveSig] int GetShareMode(string pszDeviceName, IntPtr pMode);
        [PreserveSig] int SetShareMode(string pszDeviceName, IntPtr pMode);
        [PreserveSig] int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string pszDeviceName, [MarshalAs(UnmanagedType.Bool)] bool bFxStore, ref PROPERTYKEY key, out PROPVARIANT pv);
        [PreserveSig] int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string pszDeviceName, [MarshalAs(UnmanagedType.Bool)] bool bFxStore, ref PROPERTYKEY key, ref PROPVARIANT pv);
    }

    [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioEndpointVolume {
        [PreserveSig] int RegisterControlChangeNotify(IntPtr pNotify);
        [PreserveSig] int UnregisterControlChangeNotify(IntPtr pNotify);
        [PreserveSig] int GetChannelCount(out uint pnChannelCount);
        [PreserveSig] int SetMasterVolumeLevel(float fLevelDB, IntPtr pguidEventContext);
        [PreserveSig] int SetMasterVolumeLevelScalar(float fLevel, IntPtr pguidEventContext);
        [PreserveSig] int GetMasterVolumeLevel(out float pfLevelDB);
        [PreserveSig] int GetMasterVolumeLevelScalar(out float pfLevel);
        [PreserveSig] int SetChannelVolumeLevel(uint nChannel, float fLevelDB, IntPtr pguidEventContext);
        [PreserveSig] int SetChannelVolumeLevelScalar(uint nChannel, float fLevel, IntPtr pguidEventContext);
        [PreserveSig] int GetChannelVolumeLevel(uint nChannel, out float pfLevelDB);
        [PreserveSig] int GetChannelVolumeLevelScalar(uint nChannel, out float pfLevel);
        [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, IntPtr pguidEventContext);
    }

    [ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionManager2 {
        [PreserveSig] int GetAudioSessionControl(IntPtr AudioSessionGuid, uint StreamFlags, IntPtr SessionControl);
        [PreserveSig] int GetSimpleAudioVolume(IntPtr AudioSessionGuid, uint StreamFlags, out ISimpleAudioVolume AudioVolume);
        [PreserveSig] int GetSessionEnumerator(out IAudioSessionEnumerator SessionEnum);
    }

    [ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionEnumerator {
        [PreserveSig] int GetCount(out int SessionCount);
        [PreserveSig] int GetSession(int SessionCount, out IAudioSessionControl Session);
    }

    [ComImport, Guid("F4B1A599-7266-4319-A8CA-E70ACB11E8CD"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionControl {
        [PreserveSig] int Unused();
    }

    [ComImport, Guid("87CE5498-68D6-44E5-9215-6DA47EF883D8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISimpleAudioVolume {
        [PreserveSig] int SetMasterVolume(float fLevel, IntPtr EventContext);
        [PreserveSig] int GetMasterVolume(out float pfLevel);
        [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, IntPtr EventContext);
        [PreserveSig] int GetMute([MarshalAs(UnmanagedType.Bool)] out bool pbMute);
    }

    [DllImport("ole32.dll")]
    static extern int PropVariantClear(ref PROPVARIANT pvar);

    static string ReadStr(IPropertyStore st, PROPERTYKEY key) {
        PROPVARIANT pv;
        if (st.GetValue(ref key, out pv) >= 0 && pv.vt == 31 && pv.data1 != IntPtr.Zero) {
            string s = Marshal.PtrToStringUni(pv.data1) ?? "";
            PropVariantClear(ref pv);
            return s;
        }
        PropVariantClear(ref pv);
        return "";
    }

    public static string ConfigureAll() {
        var CLSID_MMDeviceEnumerator = new Guid("BCDE0395-E52F-467C-8E3D-C4579291692E");
        var CLSID_PolicyConfigClient = new Guid("870AF99C-171D-4F9E-AF0D-E63DF40C2BC9");
        var enumerator = (IMMDeviceEnumerator)Activator.CreateInstance(Type.GetTypeFromCLSID(CLSID_MMDeviceEnumerator));
        var policy = (IPolicyConfig)Activator.CreateInstance(Type.GetTypeFromCLSID(CLSID_PolicyConfigClient));

        IMMDeviceCollection col;
        int hrEnum = enumerator.EnumAudioEndpoints(0, 1, out col);
        if (hrEnum < 0 || col == null) {
            throw new COMException("EnumAudioEndpoints failed", hrEnum);
        }
        uint count = 0;
        col.GetCount(out count);

        var PK_NAME = new PROPERTYKEY { fmtid = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0"), pid = 14 };
        var PK_DESC = new PROPERTYKEY { fmtid = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0"), pid = 2 };
        var PK_IFACE = new PROPERTYKEY { fmtid = new Guid("026E516E-B814-414B-83CD-856D6FEF4822"), pid = 2 };
        var PK_INST = new PROPERTYKEY { fmtid = new Guid("78C34FC8-104A-4ACA-9EA4-524D52996E57"), pid = 256 };
        var PK_PNP = new PROPERTYKEY { fmtid = new Guid("B3F8FA53-0004-438E-9003-51A46E139BFC"), pid = 2 };
        var PK_PHYS = new PROPERTYKEY { fmtid = new Guid("1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E"), pid = 3 };
        var PK_SYSFX = new PROPERTYKEY { fmtid = new Guid("1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E"), pid = 5 };
        var PK_FULL = new PROPERTYKEY { fmtid = new Guid("1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E"), pid = 6 };

        var fmtPcm = new WAVEFORMATEXTENSIBLE {
            wFormatTag = 0xFFFE, nChannels = 4, nSamplesPerSec = 48000, nAvgBytesPerSec = 384000,
            nBlockAlign = 8, wBitsPerSample = 16, cbSize = 22, wValidBitsPerSample = 16,
            dwChannelMask = 0x33, SubFormat = new Guid("00000001-0000-0010-8000-00AA00389B71")
        };
        var fmtFlt = new WAVEFORMATEXTENSIBLE {
            wFormatTag = 0xFFFE, nChannels = 4, nSamplesPerSec = 48000, nAvgBytesPerSec = 768000,
            nBlockAlign = 16, wBitsPerSample = 32, cbSize = 22, wValidBitsPerSample = 32,
            dwChannelMask = 0x33, SubFormat = new Guid("00000003-0000-0010-8000-00AA00389B71")
        };

        var pvQuad = new PROPVARIANT { vt = 19, data1 = (IntPtr)0x33 };
        var pvOne = new PROPVARIANT { vt = 19, data1 = (IntPtr)1 };
        int endpoints = 0, sessions = 0, lastErrHr = 0;

        for (uint i = 0; i < count; i++) {
            IMMDevice dev;
            if (col.Item(i, out dev) < 0 || dev == null) continue;
            string id;
            if (dev.GetId(out id) < 0 || string.IsNullOrEmpty(id)) continue;
            IPropertyStore st;
            if (dev.OpenPropertyStore(0, out st) < 0 || st == null) continue;
            string name = ReadStr(st, PK_NAME), desc = ReadStr(st, PK_DESC), iface = ReadStr(st, PK_IFACE);
            string instUp = (ReadStr(st, PK_INST) + " " + ReadStr(st, PK_PNP)).ToUpperInvariant();
            bool match = (instUp.Contains("VID_054C") && (instUp.Contains("PID_0CE6") || instUp.Contains("PID_0DF2")))
                      || (desc + " " + iface).ToLowerInvariant().Contains("dualsense")
                      || name.ToLowerInvariant().Contains("dualsense");
            if (!match) continue;

            policy.SetPropertyValue(id, true, ref PK_SYSFX, ref pvOne);
            policy.SetPropertyValue(id, false, ref PK_PHYS, ref pvQuad);
            policy.SetPropertyValue(id, false, ref PK_FULL, ref pvQuad);
            int hr = policy.SetDeviceFormat(id, ref fmtPcm, ref fmtFlt);
            if (hr < 0) hr = policy.SetDeviceFormat(id, ref fmtPcm, ref fmtPcm);
            if (hr < 0) {
                lastErrHr = hr;
                continue;
            }

            object epVolObj;
            var iidEpVol = new Guid("5CDF2C82-841E-4546-9722-0CF74078229A");
            if (dev.Activate(ref iidEpVol, 23, IntPtr.Zero, out epVolObj) >= 0 && epVolObj is IAudioEndpointVolume epVol) {
                epVol.SetMute(false, IntPtr.Zero);
                epVol.SetMasterVolumeLevelScalar(1.0f, IntPtr.Zero);
            }

            object smObj;
            var iidSm2 = new Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F");
            if (dev.Activate(ref iidSm2, 23, IntPtr.Zero, out smObj) >= 0 && smObj is IAudioSessionManager2 sm2) {
                IAudioSessionEnumerator sEnum;
                if (sm2.GetSessionEnumerator(out sEnum) >= 0 && sEnum != null) {
                    int sCount;
                    if (sEnum.GetCount(out sCount) >= 0) {
                        for (int s = 0; s < sCount; s++) {
                            IAudioSessionControl sc;
                            if (sEnum.GetSession(s, out sc) >= 0 && sc is ISimpleAudioVolume sav) {
                                sav.SetMute(false, IntPtr.Zero);
                                sav.SetMasterVolume(1.0f, IntPtr.Zero);
                                sessions++;
                            }
                        }
                    }
                }
            }
            endpoints++;
            Console.WriteLine("Configured: " + name);
        }

        if (endpoints == 0) {
            if (lastErrHr < 0) {
                throw new COMException("Failed configuring DualSense audio format (run elevated without -NoElevate).", lastErrHr);
            }
            throw new InvalidOperationException("No active DualSense audio endpoint found. Attach DualSense via DualSense Bridge first.");
        }
        return string.Format("OK: {0} endpoint(s) set to Quadraphonic 4ch 48kHz / Enhancements OFF / 100%, {1} mixer session(s) updated.", endpoints, sessions);
    }
}
'@

Add-Type -TypeDefinition $code -Language CSharp
$msg = [DualSenseAudioCfg]::ConfigureAll()
Write-Host $msg -ForegroundColor Green
if ($Host.Name -eq 'ConsoleHost') { Start-Sleep -Seconds 2 }
