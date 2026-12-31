import unittest

from tools.test_wind_bursts_all_push_parity import proves


class WindBurstProofTests(unittest.TestCase):
    control = 'tick 2 one_charge pos 176.5 -60.0 4.5 motion 0.1 0.2 0.3'
    two_prefix = 'tick 2 two_charges '

    def transcript(self, two_line):
        return [self.control, two_line] if two_line is not None else [self.control]

    def test_requires_observable_motion_difference_between_lanes(self):
        for ineffective in (
            None,
            'gone',
            'pos 176.5 -60.0 10.5',
            'pos 176.5 -60.0 10.5 motion 0.1 0.2 0.3',
            'pos 176.5 -60.0 10.5 motion 0.0 0.0 0.0',
            'pos 176.5 -60.0 10.5 motion -0.0 0.0 0.0',
            'pos 176.5 -60.0 10.5 motion ',
            'pos 176.5 -60.0 10.5 motion 0.2 0.4',
            'pos 176.5 -60.0 10.5 motion - 0.4 0.0',
            'pos 176.5 -60.0 10.5 motion nan 0.4 0.0',
            'pos 176.5 -60.0 10.5 motion inf 0.4 0.0',
        ):
            with self.subTest(reply=ineffective):
                line = None if ineffective is None else self.two_prefix + ineffective
                self.assertIsNotNone(proves(self.transcript(line)))
        pushed = self.two_prefix + 'pos 176.5 -60.0 10.5 motion 0.2 0.4 0.0'
        self.assertIsNone(proves(self.transcript(pushed)))

    def test_requires_motion_for_the_control_lane_too(self):
        pushed = self.two_prefix + 'pos 176.5 -60.0 10.5 motion 0.2 0.4 0.0'
        for control in (
            None,
            'tick 2 one_charge gone',
            'tick 2 one_charge pos 176.5 -60.0 4.5',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion ',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion 0.0 0.0 0.0',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion - 0.2 0.3',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion 0.1 nan 0.3',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion 0.1 inf 0.3',
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion 0.1 0.2',
        ):
            with self.subTest(control=control):
                lines = [control, pushed] if control is not None else [pushed]
                self.assertIsNotNone(proves(lines))

    def test_accepts_distinct_nonzero_negative_motion(self):
        lines = [
            'tick 2 one_charge pos 176.5 -60.0 4.5 motion -0.1 0.2 0.3',
            self.two_prefix + 'pos 176.5 -60.0 10.5 motion -0.2 0.4 0.0',
        ]
        self.assertIsNone(proves(lines))
