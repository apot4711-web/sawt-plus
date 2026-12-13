//go:build windows

package audio

import (
	"fmt"
	"runtime"
	"sort"
	"strings"

	"github.com/go-ole/go-ole"
	"github.com/moutend/go-wca/pkg/wca"
)

// withCOM pins the goroutine to its OS thread, initialises COM in the
// multi-threaded apartment and runs fn. Every Core Audio call on Windows must
// happen on a COM-initialised thread; goroutines can migrate between threads,
// hence the lock.
func withCOM(fn func() error) error {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	owned, err := comInit()
	if err != nil {
		return err
	}
	if owned {
		defer ole.CoUninitialize()
	}
	return fn()
}

// comInit initialises COM on the current thread. go-ole reports S_FALSE
// (already initialised) as an error although it is success; in that case this
// thread does not own the uninitialise.
func comInit() (bool, error) {
	err := ole.CoInitializeEx(0, ole.COINIT_MULTITHREADED)
	if err == nil {
		return true, nil
	}
	if oleErr, ok := err.(*ole.OleError); ok && oleErr.Code() == 1 { // S_FALSE
		return false, nil
	}
	return false, err
}

// ListDevices enumerates the Windows playback (render) endpoints, including
// disabled and unplugged ones, so the CLI can explain why a cable is not
// usable instead of claiming it is missing.
func ListDevices() ([]Device, error) {
	var devices []Device
	err := withCOM(func() error {
		var err error
		devices, err = listDevicesCOM()
		return err
	})
	return devices, err
}

func listDevicesCOM() ([]Device, error) {
	mmde, dc, err := openCollection()
	if err != nil {
		return nil, err
	}
	defer mmde.Release()
	defer dc.Release()

	var count uint32
	if err := dc.GetCount(&count); err != nil {
		return nil, err
	}
	devices := make([]Device, 0, count)
	for i := uint32(0); i < count; i++ {
		var mmd *wca.IMMDevice
		if err := dc.Item(i, &mmd); err != nil {
			continue
		}
		d := describeDevice(mmd)
		mmd.Release()
		if d.Name == "" {
			continue
		}
		devices = append(devices, d)
	}

	sort.Slice(devices, func(i, j int) bool {
		if devices[i].Active != devices[j].Active {
			return devices[i].Active
		}
		return strings.ToLower(devices[i].DisplayName()) < strings.ToLower(devices[j].DisplayName())
	})
	return devices, nil
}

// findDeviceCOM returns the matching endpoint, keeping one COM reference; the
// caller must release it. COM must already be initialised on this thread.
func findDeviceCOM(pattern string) (*wca.IMMDevice, Device, error) {
	mmde, dc, err := openCollection()
	if err != nil {
		return nil, Device{}, err
	}
	defer mmde.Release()
	defer dc.Release()

	var count uint32
	if err := dc.GetCount(&count); err != nil {
		return nil, Device{}, err
	}

	infos := make([]Device, 0, count)
	refs := make([]*wca.IMMDevice, 0, count)
	for i := uint32(0); i < count; i++ {
		var mmd *wca.IMMDevice
		if err := dc.Item(i, &mmd); err != nil {
			continue
		}
		infos = append(infos, describeDevice(mmd))
		refs = append(refs, mmd)
	}

	matched, ok := MatchDevice(infos, pattern)
	if !ok {
		releaseAll(refs)
		return nil, Device{}, MissingDeviceError(pattern, infos)
	}
	if !matched.Active {
		releaseAll(refs)
		return nil, Device{}, fmt.Errorf("audio device %q is %s; enable it in the Windows sound settings",
			matched.DisplayName(), matched.State)
	}

	for i := range infos {
		if sameEndpoint(infos[i], matched) {
			keep, keepInfo := refs[i], infos[i]
			refs[i] = nil
			releaseAll(refs)
			return keep, keepInfo, nil
		}
	}
	releaseAll(refs)
	return nil, Device{}, MissingDeviceError(pattern, infos)
}

func openCollection() (*wca.IMMDeviceEnumerator, *wca.IMMDeviceCollection, error) {
	var mmde *wca.IMMDeviceEnumerator
	if err := wca.CoCreateInstance(wca.CLSID_MMDeviceEnumerator, 0, wca.CLSCTX_ALL, wca.IID_IMMDeviceEnumerator, &mmde); err != nil {
		return nil, nil, err
	}
	var dc *wca.IMMDeviceCollection
	if err := mmde.EnumAudioEndpoints(wca.ERender, wca.DEVICE_STATEMASK_ALL, &dc); err != nil {
		mmde.Release()
		return nil, nil, err
	}
	return mmde, dc, nil
}

func describeDevice(mmd *wca.IMMDevice) Device {
	d := Device{State: "unknown"}
	var state uint32
	if err := mmd.GetState(&state); err == nil {
		d.State = stateName(state)
		d.Active = state&wca.DEVICE_STATE_ACTIVE != 0
	}
	if id, err := deviceID(mmd); err == nil {
		d.ID = id
	}

	var ps *wca.IPropertyStore
	if err := mmd.OpenPropertyStore(wca.STGM_READ, &ps); err != nil {
		return d
	}
	defer ps.Release()

	d.Name = propertyString(ps, &wca.PKEY_Device_FriendlyName)
	if d.Name == "" {
		d.Name = propertyString(ps, &wca.PKEY_Device_DeviceDesc)
	}
	d.Adapter = propertyString(ps, &wca.PKEY_DeviceInterface_FriendlyName)
	return d
}

func propertyString(ps *wca.IPropertyStore, key *wca.PROPERTYKEY) string {
	var pv wca.PROPVARIANT
	if err := ps.GetValue(key, &pv); err != nil {
		return ""
	}
	defer pv.Clear()
	return strings.TrimSpace(pv.String())
}

func deviceID(mmd *wca.IMMDevice) (string, error) {
	var id string
	if err := mmd.GetId(&id); err != nil {
		return "", err
	}
	return id, nil
}

func stateName(state uint32) string {
	switch {
	case state&wca.DEVICE_STATE_ACTIVE != 0:
		return "active"
	case state&wca.DEVICE_STATE_DISABLED != 0:
		return "disabled"
	case state&wca.DEVICE_STATE_NOTPRESENT != 0:
		return "not present"
	case state&wca.DEVICE_STATE_UNPLUGGED != 0:
		return "unplugged"
	default:
		return "unknown"
	}
}

func sameEndpoint(a, b Device) bool {
	if a.ID != "" && b.ID != "" {
		return a.ID == b.ID
	}
	return a.DisplayName() == b.DisplayName()
}

func releaseAll(refs []*wca.IMMDevice) {
	for _, ref := range refs {
		if ref != nil {
			ref.Release()
		}
	}
}
